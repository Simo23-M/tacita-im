//! The nickname of this person, and finding others by theirs. See ADR 0040. On the global
//! relay it is what makes them a user: see ADR 0041.
//!
//! A nickname leads to the public id (ADR 0027) of one device, the holder. Whoever asks for
//! it sends a request there. All the devices of the person know it and its key, so any of
//! them can take the place of a holder that is lost.
//!
//! Nothing here talks to the relay. What must be told to it is in a [`Claim`] or a
//! [`Leaving`], and the answer comes back with the method that each one names.

use rusqlite::{OptionalExtension as _, params};

use super::requests::{public_mailbox, publish, unpublish};
use super::{Client, devices, end_chats, now, recovery};
use crate::address::{QueueId, RelayAddress};
use crate::device::groups::Roster;
use crate::device::{Device, Identity};
use crate::invite::PublicId;
use crate::nickname::{self, NameId, NameKey, Nickname, Record};
use crate::store::Transaction;
use crate::sync::{SharedNickname, Sync};
use crate::{Error, Result};

const DAY: u64 = 24 * 60 * 60;
/// How long one can be busy taking a nickname before giving it back, in seconds.
const TAKING: u64 = 10 * 60;
/// How much two clocks can differ, in seconds. A chat that began this little before the other
/// person came back could be the new one, so it stays.
const CLOCKS: u64 = 60 * 60;
/// After this a relay has forgotten a nickname by itself, except the global one.
const FORGOTTEN: u64 = 90 * DAY;

/// The nickname of this person.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct OwnNickname {
    pub relay: RelayAddress,
    pub name: Nickname,
    /// Whether this is the device that receives the requests.
    pub here: bool,
    /// Whether someone else has it now, for example because all the devices were off for
    /// months.
    pub lost: bool,
}

/// To tell a relay: this nickname is ours, and leads here.
#[derive(Clone)]
pub struct Claim {
    pub relay: RelayAddress,
    pub name: Nickname,
    pub id: NameId,
    /// With which it is held, if it is.
    pub key: NameKey,
    /// With which it will be.
    pub next: NameKey,
    pub record: Vec<u8>,
}

/// To tell a relay: this nickname is free again.
#[derive(Clone)]
pub struct Leaving {
    pub relay: RelayAddress,
    pub name: Nickname,
    pub id: NameId,
    pub key: NameKey,
}

/// Someone with the nickname that was looked for.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Found {
    /// Which the relay could have invented: it proves nothing about who they are.
    pub id: PublicId,
    /// Whether it is this person.
    pub own: bool,
    /// The chat with them, or the request, if there is one.
    pub chat: Option<QueueId>,
}

/// Whether this person is registered on the global relay.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum User {
    /// There is no global relay.
    Unneeded,
    /// They must take a nickname there with [`Client::take_nickname`], or have the one of
    /// before back with [`Client::recover`].
    Missing,
    Registered,
    /// They were, and now are on another device, with their recovery key. What is here is of
    /// use only to read. See ADR 0042.
    Moved,
}

impl Client {
    /// Only the first device registers the person: the others are of someone who has.
    pub fn user(&mut self) -> Result<User> {
        self.store.transaction(user)
    }

    pub fn nickname(&mut self) -> Result<Option<OwnNickname>> {
        self.store.transaction(|db| {
            let me = Device::open(db)?.identity();
            Ok(load(db)?.and_then(|row| {
                let held = row.held?;
                Some(OwnNickname {
                    relay: held.relay,
                    name: held.name,
                    here: row.holder == me,
                    lost: row.lost,
                })
            }))
        })
    }

    /// Prepares to take a nickname, or to receive here what is written to the one that
    /// another device of this person holds. It creates the public id if there is none. If
    /// there is, the nickname must be on the same relay, but the global one takes it away
    /// from any other, where it stops working.
    ///
    /// Then call [`Client::nickname_taken`] or [`Client::nickname_not_taken`].
    pub fn take_nickname(&mut self, relay: &RelayAddress, name: &Nickname) -> Result<Claim> {
        self.store.transaction(|db| {
            if db.global.is_some_and(|global| global != relay) {
                return Err(Error::OtherRelay);
            }
            // The same identity would be on two devices.
            if recovery::has_moved(db)? {
                return Err(Error::NoUser);
            }
            match public_mailbox(db)? {
                None => drop(publish(db, relay)?),
                Some(mailbox) if mailbox.address().relay() == relay => {}
                Some(_) if db.global.is_none() => return Err(Error::OtherRelay),
                Some(_) => {
                    unpublish(db)?;
                    publish(db, relay)?;
                    follow_public_id(db)?;
                }
            }
            let held = load(db)?.and_then(|row| row.held);
            let held = held.filter(|held| held.relay == *relay && held.name == *name);
            // Perhaps the relay said yes the last time, and nobody heard it.
            let fresh = match taking(db, relay, name)? {
                Some(key) => key,
                None => NameKey::new()?,
            };
            let (key, next) = held.map_or((fresh, fresh), |held| {
                (held.key, held.next.unwrap_or(fresh))
            });
            leave(db, (relay, name, next), now() + TAKING)?;
            claim(db, relay, name, (key, next))
        })
    }

    /// The relay has said yes. The nickname from before, if any, is given back.
    pub fn nickname_taken(&mut self, claim: &Claim) -> Result<()> {
        self.store.transaction(|db| {
            let me = Device::open(db)?.identity();
            let before = load(db)?;
            let version = before.as_ref().map_or(0, |row| row.version) + 1;
            if let Some(held) = before.and_then(|row| row.held)
                && (held.relay != claim.relay || held.name != claim.name)
            {
                give_back(db, &held)?;
            }
            stay(db, claim)?;
            recovery::follow_nickname(db, &claim.relay)?;
            let row = Row {
                version,
                holder: me,
                held: Some(Held {
                    relay: claim.relay.clone(),
                    name: claim.name.clone(),
                    key: claim.next,
                    next: None,
                }),
                renewed: today(),
                lost: false,
            };
            save(db, &row)?;
            share(db)
        })
    }

    /// The relay has said no: someone else has it. If nobody knows what it has said, do not
    /// call this: after a while the nickname is given back, in case it was a yes.
    pub fn nickname_not_taken(&mut self, claim: &Claim) -> Result<()> {
        self.store.transaction(|db| stay(db, claim))
    }

    /// Gives the nickname back. Anyone can take it then.
    pub fn drop_nickname(&mut self) -> Result<()> {
        self.store.transaction(give_up)
    }

    /// The nickname to tell the relay about again, if it is time: once a day, and after
    /// changes. Then call [`Client::nickname_renewed`] or [`Client::nickname_lost`].
    pub fn nickname_to_renew(&mut self) -> Result<Option<Claim>> {
        self.store.transaction(|db| {
            let me = Device::open(db)?.identity();
            let Some(row) = load(db)?.filter(|row| row.holder == me && !row.lost) else {
                return Ok(None);
            };
            match row.held {
                Some(held) if row.renewed != today() || held.next.is_some() => {
                    let next = held.next.unwrap_or(held.key);
                    claim(db, &held.relay, &held.name, (held.key, next)).map(Some)
                }
                _ => Ok(None),
            }
        })
    }

    pub fn nickname_renewed(&mut self, claim: &Claim) -> Result<()> {
        self.store.transaction(|db| {
            let Some((mut row, mut held)) = claimed(db, claim)? else {
                return Ok(());
            };
            let changed = held.next.is_some();
            (held.key, held.next) = (claim.next, None);
            row.renewed = today();
            row.version += i64::from(changed);
            row.held = Some(held);
            save(db, &row)?;
            // The others need the new key.
            match changed {
                true => share(db),
                false => Ok(()),
            }
        })
    }

    /// The relay says that it belongs to someone else.
    pub fn nickname_lost(&mut self, claim: &Claim) -> Result<()> {
        self.store.transaction(|db| {
            if let Some((mut row, held)) = claimed(db, claim)? {
                row.held = Some(held);
                row.lost = true;
                save(db, &row)?;
            }
            Ok(())
        })
    }

    /// The nicknames to give back. After each call [`Client::nickname_left`].
    pub fn nicknames_to_leave(&mut self) -> Result<Vec<Leaving>> {
        self.store.transaction(|db| {
            let global = db.global.map(ToString::to_string);
            let sql = "DELETE FROM leaving WHERE since <= ?1 AND relay IS NOT ?2";
            db.sql
                .execute(sql, params![now().saturating_sub(FORGOTTEN), global])?;
            let sql = "SELECT relay, name, key FROM leaving WHERE since <= ?1";
            let mut statement = db.sql.prepare(sql)?;
            let rows = statement.query_map([now()], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get(2)?,
                ))
            })?;
            rows.map(|row| {
                let (relay, name, key) = row?;
                let (relay, name) = parse(&relay, &name)?;
                Ok(Leaving {
                    id: nickname::id(&relay, &name)?,
                    key: NameKey::from_bytes(key),
                    relay,
                    name,
                })
            })
            .collect()
        })
    }

    pub fn nickname_left(&mut self, leaving: &Leaving) -> Result<()> {
        self.store.transaction(|db| {
            // If it was taken again in the meantime, the relay must hear it once more.
            let sql = "UPDATE nickname SET renewed = 0 WHERE key = ?1";
            db.sql.execute(sql, [leaving.key.to_bytes()])?;
            forget(db, (&leaving.relay, &leaving.name, leaving.key))
        })
    }

    /// Whether there is, or will be, something to tell a relay.
    pub fn has_nicknames(&mut self) -> Result<bool> {
        self.store.transaction(|db| {
            let sql = "SELECT EXISTS (SELECT 1 FROM leaving)
                       OR EXISTS (SELECT 1 FROM nickname WHERE name IS NOT NULL AND NOT lost)";
            Ok(db.sql.query_row(sql, [], |row| row.get(0))?)
        })
    }

    /// Reads what a relay has for a nickname.
    pub fn read_nickname(
        &mut self,
        relay: &RelayAddress,
        name: &Nickname,
        record: &[u8],
    ) -> Result<Found> {
        let record = Record::open(record, relay, name)?;
        self.store.transaction(|db| {
            let us = Device::open(db)?.person();
            // A chat from before they began again leads to a device that they have lost.
            let before = record.restarted.min(now()).saturating_sub(CLOCKS);
            if before > 0 && *record.person() != us {
                end_chats(db, record.person(), before)?;
            }
            Ok(Found {
                own: *record.person() == us,
                chat: chat_with(db, &record)?,
                id: record.id,
            })
        })
    }
}

pub(super) fn user(db: &Transaction) -> Result<User> {
    let Some(global) = db.global else {
        return Ok(User::Unneeded);
    };
    if Device::open(db)?.owner().is_some() {
        return Ok(User::Registered);
    }
    if recovery::has_moved(db)? {
        return Ok(User::Moved);
    }
    let held = load(db)?.filter(|row| !row.lost).and_then(|row| row.held);
    Ok(match held {
        Some(held) if held.relay == *global => User::Registered,
        _ => User::Missing,
    })
}

/// What a backup on this relay says about the nickname, if it is there.
pub(super) fn to_recover(
    db: &Transaction,
    relay: &RelayAddress,
) -> Result<Option<(Nickname, NameKey, Option<NameKey>)>> {
    let held = load(db)?.filter(|row| !row.lost).and_then(|row| row.held);
    let held = held.filter(|held| held.relay == *relay);
    Ok(held.map(|held| (held.name, held.key, held.next)))
}

/// The nickname that the person had, which from now on leads to this device. The relay must
/// be told, and gets another key for it.
pub(super) fn recover(
    db: &Transaction,
    relay: &RelayAddress,
    name: Nickname,
    (key, next): (NameKey, Option<NameKey>),
) -> Result<()> {
    publish(db, relay)?;
    let next = match next {
        Some(next) => next,
        None => NameKey::new()?,
    };
    let row = Row {
        version: 1,
        holder: Device::open(db)?.identity(),
        held: Some(Held {
            relay: relay.clone(),
            name,
            key,
            next: Some(next),
        }),
        renewed: 0,
        lost: false,
    };
    save(db, &row)
}

struct Row {
    version: i64,
    holder: Identity,
    held: Option<Held>,
    renewed: u64,
    lost: bool,
}

struct Held {
    relay: RelayAddress,
    name: Nickname,
    key: NameKey,
    next: Option<NameKey>,
}

fn today() -> u64 {
    now() / DAY
}

fn parse(relay: &str, name: &str) -> Result<(RelayAddress, Nickname)> {
    let damaged = |_| Error::Damaged;
    Ok((
        relay.parse().map_err(damaged)?,
        name.parse().map_err(damaged)?,
    ))
}

fn load(db: &Transaction) -> Result<Option<Row>> {
    let sql = "SELECT version, holder, renewed, lost, relay, name, key, next FROM nickname";
    let row = db.sql.query_row(sql, [], |row| {
        let held: Option<String> = row.get(4)?;
        let held = match held {
            Some(relay) => Some((
                relay,
                row.get::<_, String>(5)?,
                row.get::<_, [u8; 16]>(6)?,
                row.get::<_, Option<[u8; 16]>>(7)?,
            )),
            None => None,
        };
        Ok((
            row.get(0)?,
            row.get::<_, Vec<u8>>(1)?,
            row.get(2)?,
            row.get(3)?,
            held,
        ))
    });
    let Some((version, holder, renewed, lost, held)) = row.optional()? else {
        return Ok(None);
    };
    let held = match held {
        Some((relay, name, key, next)) => {
            let (relay, name) = parse(&relay, &name)?;
            Some(Held {
                relay,
                name,
                key: NameKey::from_bytes(key),
                next: next.map(NameKey::from_bytes),
            })
        }
        None => None,
    };
    Ok(Some(Row {
        version,
        holder: Identity::from_bytes(&holder),
        held,
        renewed,
        lost,
    }))
}

fn save(db: &Transaction, row: &Row) -> Result<()> {
    let held = row.held.as_ref();
    let sql = "INSERT OR REPLACE INTO nickname
               (id, version, holder, renewed, lost, relay, name, key, next)
               VALUES (1, ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)";
    db.sql.execute(
        sql,
        params![
            row.version,
            row.holder.as_bytes(),
            row.renewed,
            row.lost,
            held.map(|held| held.relay.to_string()),
            held.map(|held| held.name.as_str()),
            held.map(|held| held.key.to_bytes()),
            held.and_then(|held| held.next).map(NameKey::to_bytes),
        ],
    )?;
    Ok(())
}

/// The row that a claim was made for, unless something has changed meanwhile.
fn claimed(db: &Transaction, claim: &Claim) -> Result<Option<(Row, Held)>> {
    let Some(mut row) = load(db)? else {
        return Ok(None);
    };
    let me = Device::open(db)?.identity();
    let held = row.held.take().filter(|held| {
        let next = held.next.unwrap_or(held.key);
        row.holder == me
            && (&held.relay, &held.name) == (&claim.relay, &claim.name)
            && (held.key, next) == (claim.key, claim.next)
    });
    Ok(held.map(|held| (row, held)))
}

fn claim(
    db: &Transaction,
    relay: &RelayAddress,
    name: &Nickname,
    (key, next): (NameKey, NameKey),
) -> Result<Claim> {
    let device = Device::open(db)?;
    let mailbox = public_mailbox(db)?.ok_or(Error::Damaged)?;
    let record = Record {
        id: PublicId {
            destination: mailbox.destination()?,
            identity: device.identity(),
        },
        owner: device.owner().cloned(),
        restarted: device.restarted()?,
    };
    Ok(Claim {
        relay: relay.clone(),
        name: name.clone(),
        id: nickname::id(relay, name)?,
        key,
        next,
        record: record.seal(&device, relay, name)?,
    })
}

type Named<'a> = (&'a RelayAddress, &'a Nickname, NameKey);

fn leave(db: &Transaction, (relay, name, key): Named, since: u64) -> Result<()> {
    let sql = "INSERT OR REPLACE INTO leaving (relay, name, key, since) VALUES (?1, ?2, ?3, ?4)";
    let params = params![relay.to_string(), name.as_str(), key.to_bytes(), since];
    db.sql.execute(sql, params)?;
    Ok(())
}

/// The key of a nickname that was being taken, or given back, if the relay has not yet
/// heard that it is free.
fn taking(db: &Transaction, relay: &RelayAddress, name: &Nickname) -> Result<Option<NameKey>> {
    let sql = "SELECT key FROM leaving WHERE relay = ?1 AND name = ?2
               ORDER BY since DESC LIMIT 1";
    let params = params![relay.to_string(), name.as_str()];
    let key = db.sql.query_row(sql, params, |row| row.get(0)).optional()?;
    Ok(key.map(NameKey::from_bytes))
}

fn forget(db: &Transaction, (relay, name, key): Named) -> Result<()> {
    let sql = "DELETE FROM leaving WHERE relay = ?1 AND name = ?2 AND key = ?3";
    let params = params![relay.to_string(), name.as_str(), key.to_bytes()];
    db.sql.execute(sql, params)?;
    Ok(())
}

fn stay(db: &Transaction, claim: &Claim) -> Result<()> {
    forget(db, (&claim.relay, &claim.name, claim.next))
}

fn give_back(db: &Transaction, held: &Held) -> Result<()> {
    // Either could be the one in use.
    for key in [Some(held.key), held.next].into_iter().flatten() {
        leave(db, (&held.relay, &held.name, key), now())?;
    }
    Ok(())
}

fn give_up(db: &Transaction) -> Result<()> {
    recovery::forget(db)?;
    let Some(mut row) = load(db)? else {
        return Ok(());
    };
    let Some(held) = row.held.take() else {
        return Ok(());
    };
    if !row.lost {
        give_back(db, &held)?;
    }
    row.version += 1;
    row.holder = Device::open(db)?.identity();
    row.lost = false;
    save(db, &row)?;
    share(db)
}

/// The public id has changed or gone, and with it what the nickname leads to.
pub(super) fn follow_public_id(db: &Transaction) -> Result<()> {
    let me = Device::open(db)?.identity();
    let Some(mut row) = load(db)?.filter(|row| row.holder == me) else {
        return Ok(());
    };
    let Some(held) = &row.held else {
        return Ok(());
    };
    let mailbox = public_mailbox(db)?;
    if mailbox.is_none_or(|mailbox| *mailbox.address().relay() != held.relay) {
        return give_up(db);
    }
    row.renewed = 0;
    save(db, &row)
}

/// Tells the other devices of this person.
pub(super) fn share(db: &Transaction) -> Result<()> {
    let Some(row) = load(db)?.filter(|row| !row.lost) else {
        return Ok(());
    };
    devices::tell(
        db,
        &Sync::Nickname(SharedNickname {
            version: row.version,
            holder: row.holder,
            held: row.held.map(|held| (held.relay, held.name, held.key)),
        }),
    )
}

/// Another device of this person has changed it.
pub(super) fn adopt(db: &Transaction, shared: SharedNickname) -> Result<()> {
    let before = load(db)?;
    let me = Device::open(db)?.identity();
    let left = shared.held.is_none();
    if let Some(row) = &before {
        let rank = |version: i64, holder: &Identity| (version, holder.as_bytes().to_vec());
        if rank(shared.version, &shared.holder) <= rank(row.version, &row.holder) {
            return Ok(());
        }
        // Both have taken one at the same time, and theirs wins.
        if let Some(held) = &row.held
            && row.holder == me
            && !row.lost
            && shared
                .held
                .as_ref()
                .is_none_or(|(relay, name, _)| (relay, name) != (&held.relay, &held.name))
        {
            give_back(db, held)?;
        }
    }
    let row = Row {
        version: shared.version,
        holder: shared.holder,
        held: shared.held.map(|(relay, name, key)| Held {
            relay,
            name,
            key,
            next: None,
        }),
        renewed: 0,
        lost: false,
    };
    save(db, &row)?;
    match left {
        true => recovery::forget(db),
        false => Ok(()),
    }
}

/// Some devices of this person are no longer theirs. They know the key, so it must change,
/// and if one was the holder the first device takes its place.
pub(super) fn devices_removed(db: &Transaction, device: &Device, now: &Roster) -> Result<()> {
    let Some(mut row) = load(db)?.filter(|row| !row.lost) else {
        return Ok(());
    };
    let Some(held) = &mut row.held else {
        return Ok(());
    };
    let me = device.identity();
    if row.holder != me {
        if now.member(&row.holder).is_some() || device.owner().is_some() {
            return Ok(());
        }
        match public_mailbox(db)? {
            None => drop(publish(db, &held.relay)?),
            Some(mailbox) if *mailbox.address().relay() == held.relay => {}
            Some(_) => return give_up(db),
        }
        row.holder = me;
        row.version += 1;
    }
    held.next = Some(NameKey::new()?);
    row.renewed = 0;
    save(db, &row)
}

fn chat_with(db: &Transaction, record: &Record) -> Result<Option<QueueId>> {
    let sql = "SELECT mailbox FROM conversations
               WHERE peer_identity IN (?1, ?2) AND NOT closed
               UNION ALL
               SELECT queue FROM mailboxes WHERE asked IN (?1, ?2)
               AND queue NOT IN (SELECT mailbox FROM conversations)
               LIMIT 1";
    let params = params![record.id.identity.as_bytes(), record.person().as_bytes()];
    let queue = db.sql.query_row(sql, params, |row| row.get(0)).optional()?;
    Ok(queue.map(QueueId::from_bytes))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Store;

    fn relay(host: &str) -> RelayAddress {
        RelayAddress::new([1; 32], host).unwrap()
    }

    fn client() -> Client {
        Client::open(Store::in_memory().unwrap()).unwrap()
    }

    fn name(text: &str) -> Nickname {
        text.parse().unwrap()
    }

    fn take(client: &mut Client, text: &str) -> Claim {
        let claim = client.take_nickname(&relay("a.example"), &name(text));
        let claim = claim.unwrap();
        client.nickname_taken(&claim).unwrap();
        claim
    }

    fn left(client: &mut Client) -> Vec<String> {
        let leaving = client.nicknames_to_leave().unwrap();
        leaving.iter().map(|it| it.name.to_string()).collect()
    }

    fn execute(client: &mut Client, sql: &str) {
        client
            .store
            .transaction(|db| Ok(db.sql.execute_batch(sql)?))
            .unwrap();
    }

    #[test]
    fn a_nickname_leads_to_the_public_id() {
        let (mut ann, mut bob) = (client(), client());
        assert_eq!(ann.nickname(), Ok(None));
        let claim = take(&mut ann, "ann");
        let own = ann.nickname().unwrap().unwrap();
        assert!(own.here && !own.lost && own.name == name("ann"));
        let found = |client: &mut Client| {
            let found = client.read_nickname(&claim.relay, &claim.name, &claim.record);
            found.unwrap()
        };
        let seen = found(&mut bob);
        assert_eq!(Some(&seen.id), ann.public_id().unwrap().as_ref());
        assert!(!seen.own && seen.chat.is_none());
        assert!(found(&mut ann).own);
        // Bob writes to her, and from then on he finds what he has written.
        let queue = bob.request(&seen.id, &claim.relay, "Bob", "hi").unwrap();
        assert_eq!(found(&mut bob).chat, Some(queue));
    }

    #[test]
    fn the_relay_is_told_once_a_day_and_after_changes() {
        let mut ann = client();
        take(&mut ann, "ann");
        assert!(ann.has_nicknames().unwrap());
        assert!(ann.nickname_to_renew().unwrap().is_none());
        execute(&mut ann, "UPDATE nickname SET renewed = renewed - 1");
        let claim = ann.nickname_to_renew().unwrap().unwrap();
        assert!(claim.key == claim.next);
        ann.nickname_renewed(&claim).unwrap();
        assert!(ann.nickname_to_renew().unwrap().is_none());

        ann.publish(&relay("a.example")).unwrap();
        let again = ann.nickname_to_renew().unwrap().unwrap();
        assert!(again.record != claim.record);
        // What was asked before the last change says nothing about it.
        take(&mut ann, "anna");
        ann.nickname_lost(&again).unwrap();
        assert!(!ann.nickname().unwrap().unwrap().lost);
        assert_eq!(left(&mut ann), ["ann"]);
    }

    #[test]
    fn without_its_public_id_a_nickname_is_given_back() {
        for leave in [
            |client: &mut Client| client.unpublish(),
            |client: &mut Client| client.publish(&relay("b.example")).map(drop),
            |client: &mut Client| client.drop_nickname(),
        ] {
            let mut ann = client();
            let claim = take(&mut ann, "ann");
            leave(&mut ann).unwrap();
            assert_eq!(ann.nickname(), Ok(None));
            let leaving = ann.nicknames_to_leave().unwrap();
            assert!(leaving.len() == 1 && leaving[0].key == claim.next);
            ann.nickname_left(&leaving[0]).unwrap();
            assert!(!ann.has_nicknames().unwrap());
        }
    }

    #[test]
    fn a_nickname_must_be_where_the_public_id_is() {
        let mut ann = client();
        ann.publish(&relay("b.example")).unwrap();
        let taken = ann.take_nickname(&relay("a.example"), &name("ann"));
        assert_eq!(taken.err(), Some(Error::OtherRelay));
    }

    /// Otherwise nobody could use it for months.
    #[test]
    fn what_was_taken_halfway_is_given_back() {
        let mut ann = client();
        ann.take_nickname(&relay("a.example"), &name("ann"))
            .unwrap();
        assert_eq!(ann.nickname(), Ok(None));
        // Not while it is still being asked.
        assert!(left(&mut ann).is_empty() && ann.has_nicknames().unwrap());
        execute(&mut ann, "UPDATE leaving SET since = since - 601");
        assert_eq!(left(&mut ann), ["ann"]);
        // Unless someone else had it.
        let claim = ann.take_nickname(&relay("a.example"), &name("bob"));
        ann.nickname_not_taken(&claim.unwrap()).unwrap();
        execute(&mut ann, "UPDATE leaving SET since = since - 601");
        assert_eq!(left(&mut ann), ["ann"]);
        // After months the relay has done it by itself.
        execute(&mut ann, "UPDATE leaving SET since = 0");
        assert!(left(&mut ann).is_empty() && !ann.has_nicknames().unwrap());
    }

    #[test]
    fn whoever_did_not_hear_the_answer_can_ask_again() {
        let mut ann = client();
        let mut ask = |text| ann.take_nickname(&relay("a.example"), &name(text)).unwrap();
        let (first, again) = (ask("ann"), ask("ann"));
        assert!(first.next == again.key && again.key == again.next);
        assert!(ask("anna").key != first.key);
        // The same if it was being given back, and then the relay is told again.
        ann.nickname_taken(&again).unwrap();
        ann.drop_nickname().unwrap();
        let leaving = ann.nicknames_to_leave().unwrap().pop().unwrap();
        assert!(take(&mut ann, "ann").next == leaving.key);
        assert!(ann.nickname_to_renew().unwrap().is_none());
        ann.nickname_left(&leaving).unwrap();
        assert!(ann.nickname_to_renew().unwrap().is_some());
    }

    #[test]
    fn a_user_is_whoever_has_a_nickname_on_the_global_relay() {
        let global = relay("a.example");
        let mut ann = client();
        assert_eq!(ann.user(), Ok(User::Unneeded));
        // From before there was one.
        let old = ann.publish(&relay("b.example")).unwrap();
        let claim = ann.take_nickname(&relay("b.example"), &name("ann"));
        ann.nickname_taken(&claim.unwrap()).unwrap();
        let mut ann = ann.with_global(global.clone()).unwrap();
        assert_eq!(ann.user(), Ok(User::Missing));
        let elsewhere = ann.take_nickname(&relay("b.example"), &name("anna"));
        assert_eq!(elsewhere.err(), Some(Error::OtherRelay));

        take(&mut ann, "ann");
        assert_eq!(ann.user(), Ok(User::Registered));
        let id = ann.public_id().unwrap().unwrap();
        assert!(id != old && *id.destination.address().relay() == global);
        // Only the old one is given back.
        let leaving = ann.nicknames_to_leave().unwrap();
        assert!(leaving.len() == 1 && leaving[0].relay == relay("b.example"));

        // The global relay never forgets by itself.
        ann.drop_nickname().unwrap();
        assert_eq!(ann.user(), Ok(User::Missing));
        execute(&mut ann, "UPDATE leaving SET since = 0");
        let leaving = ann.nicknames_to_leave().unwrap();
        assert!(leaving.len() == 1 && leaving[0].relay == global);
    }

    #[test]
    fn one_can_lose_a_nickname_and_take_another() {
        let mut ann = client();
        take(&mut ann, "ann");
        execute(&mut ann, "UPDATE nickname SET renewed = 0");
        let claim = ann.nickname_to_renew().unwrap().unwrap();
        ann.nickname_lost(&claim).unwrap();
        assert!(ann.nickname().unwrap().unwrap().lost);
        assert!(ann.nickname_to_renew().unwrap().is_none());
        take(&mut ann, "anna");
        assert!(!ann.nickname().unwrap().unwrap().lost);
    }

    #[test]
    fn if_two_devices_change_it_at_once_they_end_up_with_the_same() {
        let shared = |client: &mut Client| {
            let shared = client.store.transaction(|db| {
                let row = load(db)?.unwrap();
                Ok(SharedNickname {
                    version: row.version,
                    holder: row.holder,
                    held: row.held.map(|it| (it.relay, it.name, it.key)),
                })
            });
            shared.unwrap()
        };
        let (mut phone, mut pc) = (client(), client());
        take(&mut phone, "ann");
        take(&mut pc, "anna");
        let (one, two) = (shared(&mut phone), shared(&mut pc));
        phone.store.transaction(|db| adopt(db, two)).unwrap();
        pc.store.transaction(|db| adopt(db, one)).unwrap();
        let mut names = [&mut phone, &mut pc].map(|it| it.nickname().unwrap().unwrap());
        assert_eq!(names[0].name, names[1].name);
        assert!(names[0].here != names[1].here);
        // Only the other is given back, by whoever had taken it.
        names.sort_by_key(|it| it.here);
        let mut given_back = left(&mut phone);
        given_back.extend(left(&mut pc));
        assert_eq!(given_back.len(), 1);
        assert_ne!(given_back[0], names[0].name.as_str());
    }
}
