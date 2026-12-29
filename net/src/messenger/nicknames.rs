//! Taking a nickname, keeping it, and finding others by theirs. See ADR 0040.

use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use tacita_core::address::RelayAddress;
use tacita_core::client::Client;
use tacita_core::client::nickname::Found;
use tacita_core::nickname::{self, Nickname};

use super::{Error, Messenger, Result, Shared};
use crate::relay::{self, Connection};

/// How often to look whether the relay must be told again.
const POLL: Duration = Duration::from_secs(60 * 60);
/// After the relay has not answered, or has said to wait.
const REST: Duration = Duration::from_secs(5 * 60);

/// What one of the relays of this device has said about a nickname.
pub struct Answer {
    pub relay: RelayAddress,
    /// `None` if nobody has it there.
    pub found: Result<Option<Found>>,
}

impl Messenger {
    /// Takes a nickname, or brings here one that another device of this person holds. The one
    /// from before, if any, is given back. Changes nothing if someone else has it, or if the
    /// relay does not answer. See [`Client::take_nickname`].
    pub fn take_nickname(&self, relay: &RelayAddress, name: &Nickname) -> Result<()> {
        let connection = Connection::new(relay);
        connection.check_names()?;
        let (public, claim) = self.with_client(|client| {
            let public = client.public_id()?.is_some();
            Ok((public, client.take_nickname(relay, name)?))
        })?;
        match connection.take_name(&claim) {
            Ok(()) => {
                self.with_client(|client| client.nickname_taken(&claim))?;
                self.0.receive_on_new()?;
                self.0.alarm.ring();
                Ok(())
            }
            Err(error) => {
                self.with_client(|client| {
                    if error.is_refusal() {
                        client.nickname_not_taken(&claim)?;
                    }
                    // It was created for this.
                    match public {
                        true => Ok(()),
                        false => client.unpublish(),
                    }
                })?;
                self.0.alarm.ring();
                Err(error.into())
            }
        }
    }

    /// See [`Client::drop_nickname`].
    pub fn drop_nickname(&self) -> Result<()> {
        self.change(Client::drop_nickname)
    }

    /// Looks for a nickname on the global relay or, if there is none, on every relay that
    /// this device knows. Each of them learns that it was looked for, but not which one it
    /// was, unless it can guess it.
    pub fn find(&self, name: &Nickname) -> Result<Vec<Answer>> {
        let mut relays = self.with_client(Client::relays)?;
        if relays.iter().any(|known| known.global) {
            relays.retain(|known| known.global);
        }
        let ask = |relay: &RelayAddress| -> Result<Option<Found>> {
            let connection = Connection::new(relay);
            let Some(record) = connection.find_name(nickname::id(relay, name)?)? else {
                // A relay from before nicknames says the same.
                connection.check_names()?;
                return Ok(None);
            };
            // It can end a chat, and the others must know.
            self.change(|client| client.read_nickname(relay, name, &record))
                .map(Some)
        };
        Ok(thread::scope(|scope| {
            let asked: Vec<_> = relays
                .into_iter()
                .map(|known| {
                    scope.spawn(|| Answer {
                        found: ask(&known.address),
                        relay: known.address,
                    })
                })
                .collect();
            let answers = asked.into_iter().filter_map(|asked| asked.join().ok());
            answers.collect()
        }))
    }
}

impl Shared {
    /// Tells the relays what they must know again about the nickname of this person.
    /// The same for what gives them their user back.
    pub(super) fn keep_nickname(self: &Arc<Self>) {
        let mut failed: Option<Instant> = None;
        // If it fails the loop finds out why.
        let _ = self.with_client(Client::check_recovery);
        loop {
            let rings = self.alarm.rings();
            if failed.is_none_or(|when| when.elapsed() >= REST) {
                match self.tell_nicknames() {
                    Ok(()) => failed = None,
                    Err(Error::Closed) => return,
                    // Not shown: chats do not depend on it.
                    Err(_) => failed = Some(Instant::now()),
                }
            }
            let needed =
                |client: &mut Client| Ok(client.has_nicknames()? || client.has_recovery()?);
            let limit = match self.with_client(needed) {
                Err(Error::Closed) => return,
                Ok(true) if failed.is_some() => Some(REST),
                Ok(true) => Some(POLL),
                _ => None,
            };
            self.alarm.wait(rings, limit);
        }
    }

    fn tell_nicknames(self: &Arc<Self>) -> Result<()> {
        // The backup first: it says with which keys the nickname could be held.
        self.save_recovery()?;
        if let Some(claim) = self.with_client(Client::nickname_to_renew)? {
            // It may have come here from a device that was removed, with a new public id.
            self.receive_on_new()?;
            match Connection::new(&claim.relay).take_name(&claim) {
                Ok(()) => self.with_client(|client| client.nickname_renewed(&claim))?,
                Err(relay::Error::Taken) => {
                    self.with_client(|client| client.nickname_lost(&claim))?;
                }
                Err(error) => return Err(error.into()),
            }
            // The other devices may have to know.
            self.alarm.ring();
        }
        let mut problem = None;
        for leaving in self.with_client(Client::nicknames_to_leave)? {
            match Connection::new(&leaving.relay).leave_name(&leaving) {
                Ok(()) => self.with_client(|client| client.nickname_left(&leaving))?,
                // The others may be on a relay that does answer.
                Err(error) => problem = Some(error),
            }
        }
        // After it has been told, the others know it too.
        self.save_recovery()?;
        problem.map_or(Ok(()), |error| Err(error.into()))
    }
}
