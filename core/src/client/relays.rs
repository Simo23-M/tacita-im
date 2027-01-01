//! The relays to propose when a new chat, group or public id needs one. See ADR 0037.
//!
//! Chats never move: each stays on the relay where it began, whatever happens here.

use rusqlite::OptionalExtension as _;

use super::Client;
use crate::address::RelayAddress;
use crate::store::Transaction;
use crate::{Error, Result};

/// The global relay: where every person who uses this app is registered, by nickname. It is
/// what a relay prints when it starts with `--global`. Without it there are no users, and
/// nicknames are only for those who want one on a relay that they know. See ADR 0041.
///
/// It must name a domain and not an IP address, because the nicknames depend on it.
const GLOBAL: Option<&str> = None;

pub(super) fn built_in() -> Option<RelayAddress> {
    GLOBAL.and_then(|address| address.parse().ok())
}

/// A relay that can be proposed.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct KnownRelay {
    pub address: RelayAddress,
    /// How many chats of this device are there.
    pub chats: u32,
    /// Whether it is the one where everyone is registered. It cannot be removed.
    pub global: bool,
}

impl Client {
    /// The relays that this device knows. The first is the one to propose.
    pub fn relays(&mut self) -> Result<Vec<KnownRelay>> {
        self.store.transaction(|db| {
            let sql = "SELECT address,
                              (SELECT count(*) FROM mailboxes WHERE relay = address
                               AND NOT blocked AND restored IS NULL
                               AND queue NOT IN (SELECT mailbox FROM inner_mailboxes))
                       FROM relays WHERE NOT hidden ORDER BY main DESC, number";
            db.sql
                .prepare(sql)?
                .query_map([], |row| Ok((row.get::<_, String>(0)?, row.get(1)?)))?
                .map(|row| {
                    let (address, chats) = row?;
                    let address = address.parse().map_err(|_| Error::Damaged)?;
                    Ok(KnownRelay {
                        global: db.global == Some(&address),
                        address,
                        chats,
                    })
                })
                .collect()
        })
    }

    /// Adds a relay to those known, also if it had been removed.
    pub fn add_relay(&mut self, relay: &RelayAddress) -> Result<()> {
        self.store.transaction(|db| show(db, relay))
    }

    /// The relay where everyone is registered, if there is one.
    pub fn global(&self) -> Option<&RelayAddress> {
        self.store.global.as_ref()
    }

    /// Whether [`Client::set_global`] works. Only while Tacita has no global relay of its own.
    pub fn can_set_global(&self) -> bool {
        !self.fixed_global
    }

    /// Chooses the global relay, or none. Whoever had a user on another is nobody until they
    /// register on this one. Each device of a person has to be told.
    pub fn set_global(&mut self, relay: Option<&RelayAddress>) -> Result<()> {
        if self.fixed_global {
            return Err(Error::Rejected);
        }
        self.store.transaction(|db| {
            db.sql.execute("DELETE FROM global", [])?;
            if let Some(relay) = relay {
                let sql = "INSERT INTO global (relay) VALUES (?1)";
                db.sql.execute(sql, [relay.to_string()])?;
                show(db, relay)?;
            }
            Ok(())
        })?;
        self.store.global = relay.cloned();
        Ok(())
    }

    /// No longer proposes a relay. The chats that are there go on.
    pub fn remove_relay(&mut self, relay: &RelayAddress) -> Result<()> {
        self.store.transaction(|db| {
            if db.global == Some(relay) {
                return Err(Error::Rejected);
            }
            let sql = "UPDATE relays SET hidden = 1, main = 0 WHERE address = ?1";
            db.sql.execute(sql, [relay.to_string()])?;
            Ok(())
        })
    }

    /// Proposes this relay before the others. Does nothing if it is not known.
    pub fn prefer_relay(&mut self, relay: &RelayAddress) -> Result<()> {
        self.store.transaction(|db| {
            let sql = "UPDATE relays SET main = (address = ?1)
                       WHERE EXISTS (SELECT 1 FROM relays WHERE address = ?1 AND NOT hidden)";
            db.sql.execute(sql, [relay.to_string()])?;
            Ok(())
        })
    }
}

/// See [`Client::set_global`].
pub(super) fn chosen_global(db: &Transaction) -> Result<Option<RelayAddress>> {
    let sql = "SELECT relay FROM global";
    let relay: Option<String> = db.sql.query_row(sql, [], |row| row.get(0)).optional()?;
    let relay = relay.map(|relay| relay.parse().map_err(|_| Error::Damaged));
    relay.transpose()
}

/// It is always in the list, also if it was there and had been removed.
pub(super) fn add_global(db: &Transaction) -> Result<()> {
    db.global.map_or(Ok(()), |relay| show(db, relay))
}

fn show(db: &Transaction, relay: &RelayAddress) -> Result<()> {
    let sql = "INSERT INTO relays (address) VALUES (?1)
               ON CONFLICT DO UPDATE SET hidden = 0";
    db.sql.execute(sql, [relay.to_string()])?;
    Ok(())
}

/// Remembers a relay that has just been used. If its owner had removed it, it stays so.
pub(super) fn used(db: &Transaction, relay: &RelayAddress) -> Result<()> {
    let sql = "INSERT OR IGNORE INTO relays (address) VALUES (?1)";
    db.sql.execute(sql, [relay.to_string()])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Store;

    #[test]
    fn the_global_relay_is_valid() {
        assert_eq!(GLOBAL.is_some(), built_in().is_some());
    }

    #[test]
    fn the_global_relay_can_be_chosen_if_there_is_none() {
        let relay = |host| RelayAddress::new([1; 32], host).unwrap();
        let (first, second) = (relay("a.example"), relay("b.example"));
        let mut client = Client::open(Store::in_memory().unwrap()).unwrap();
        assert!(client.can_set_global() && client.global().is_none());
        for chosen in [Some(&first), Some(&second), None, Some(&second)] {
            client.set_global(chosen).unwrap();
            assert_eq!(client.global(), chosen);
            // And when the app starts again.
            client = Client::open(client.store).unwrap();
            assert_eq!(client.global(), chosen);
        }
        let global = |known: Vec<KnownRelay>| -> Vec<_> {
            let known = known.into_iter().filter(|it| it.global);
            known.map(|it| it.address).collect()
        };
        assert_eq!(global(client.relays().unwrap()), [second]);
        // Not if the app has its own.
        let mut client = client.with_global(first.clone()).unwrap();
        assert!(!client.can_set_global());
        assert_eq!(client.set_global(None), Err(Error::Rejected));
        assert_eq!(client.global(), Some(&first));
    }

    #[test]
    fn the_global_relay_cannot_be_removed() {
        let relay = |host| RelayAddress::new([1; 32], host).unwrap();
        let (global, other) = (relay("global.example"), relay("other.example"));
        let mut client = Client::open(Store::in_memory().unwrap()).unwrap();
        // It was a relay like the others.
        client.add_relay(&global).unwrap();
        client.remove_relay(&global).unwrap();
        let mut client = client.with_global(global.clone()).unwrap();
        client.add_relay(&other).unwrap();
        assert_eq!(client.remove_relay(&global), Err(Error::Rejected));
        client.remove_relay(&other).unwrap();
        let known = client.relays().unwrap();
        assert!(known.len() == 1 && known[0].global && known[0].address == global);
    }
}
