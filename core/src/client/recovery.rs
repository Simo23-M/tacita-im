//! Having one's user back without any of one's devices. See ADR 0042.
//!
//! The first device creates a [`RecoveryKey`], shows it once and forgets it. It keeps what is
//! derived from it, to update the backup on the global relay when something in it changes.
//! Whoever writes the key on a new device takes the backup: the identity, the nickname and
//! the name. The device that had it before finds out, because the backup is held with another
//! key from then on.
//!
//! As for nicknames, nothing here talks to the relay.

use rusqlite::{OptionalExtension as _, params};

use super::nickname::{self, User};
use super::{Client, company, devices, profile};
use crate::address::RelayAddress;
use crate::device::Device;
use crate::hash::sha256;
use crate::nickname::{NameId, NameKey};
use crate::recovery::{Backup, RecoveryKey};
use crate::secret_box::SealKey;
use crate::store::Transaction;
use crate::{Error, Result};

/// Whether this person could have their user back.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Recovery {
    /// Not from here: there is no user, this is not their first device, or they are a
    /// company.
    Unavailable,
    /// They would lose it with their last device.
    Missing,
    /// There is a key.
    Ready,
}

/// A key that nobody can use yet: the relay must first have the [`Saving`].
pub struct NewRecovery {
    pub key: RecoveryKey,
    pub saving: Saving,
    seal: SealKey,
}

/// To tell a relay: keep this backup.
#[derive(Clone)]
pub struct Saving {
    pub relay: RelayAddress,
    pub place: NameId,
    /// With which it is held, if it is.
    pub key: NameKey,
    /// With which it will be.
    pub next: NameKey,
    pub record: Vec<u8>,
    hash: [u8; 32],
}

/// To tell a relay: delete this backup.
#[derive(Clone)]
pub struct Forgetting {
    pub relay: RelayAddress,
    pub place: NameId,
    pub key: NameKey,
}

impl Client {
    pub fn recovery(&mut self) -> Result<Recovery> {
        self.store.transaction(|db| {
            if !available(db)? {
                return Ok(Recovery::Unavailable);
            }
            Ok(match load(db)? {
                Some(row) if db.global == Some(&row.relay) => Recovery::Ready,
                _ => Recovery::Missing,
            })
        })
    }

    /// Prepares a key. The one from before, if any, is good until
    /// [`Client::recovery_created`], which must follow only if the relay says yes.
    pub fn new_recovery(&mut self) -> Result<NewRecovery> {
        self.store.transaction(|db| {
            let relay = match db.global {
                Some(relay) if available(db)? => relay.clone(),
                _ => return Err(Error::NoUser),
            };
            let key = RecoveryKey::new()?;
            let (place, seal) = key.derive(&relay)?;
            let held = NameKey::new()?;
            let row = Row {
                relay,
                place,
                seal,
                key: held,
                next: None,
                saved: None,
                moved: false,
            };
            Ok(NewRecovery {
                key,
                saving: saving(db, &row)?,
                seal,
            })
        })
    }

    /// The key can be shown: it is the only one that works from now on.
    pub fn recovery_created(&mut self, new: &NewRecovery) -> Result<()> {
        self.store.transaction(|db| {
            forget(db)?;
            let saving = &new.saving;
            save(
                db,
                &Row {
                    relay: saving.relay.clone(),
                    place: saving.place,
                    seal: new.seal,
                    key: saving.next,
                    next: None,
                    saved: Some(saving.hash),
                    moved: false,
                },
            )
        })
    }

    /// The backup to tell the relay about again, if something in it has changed. Then call
    /// [`Client::recovery_saved`] or [`Client::recovery_moved`].
    pub fn recovery_to_save(&mut self) -> Result<Option<Saving>> {
        self.store.transaction(|db| {
            let Some(row) = load(db)?.filter(|row| !row.moved) else {
                return Ok(None);
            };
            let saving = saving(db, &row)?;
            Ok((row.saved != Some(saving.hash)).then_some(saving))
        })
    }

    /// The backup must be told again, also if nothing has changed: whoever was off for a while
    /// finds out in this way that the user is elsewhere.
    pub fn check_recovery(&mut self) -> Result<()> {
        self.store.transaction(|db| {
            db.sql.execute("UPDATE recovery SET saved = NULL", [])?;
            Ok(())
        })
    }

    pub fn recovery_saved(&mut self, saving: &Saving) -> Result<()> {
        self.store.transaction(|db| match told(db, saving)? {
            Some(mut row) => {
                (row.key, row.next) = (saving.next, None);
                row.saved = Some(saving.hash);
                save(db, &row)
            }
            None => Ok(()),
        })
    }

    /// The relay says that it is held with another key: someone has used the recovery key.
    pub fn recovery_moved(&mut self, saving: &Saving) -> Result<()> {
        self.store.transaction(|db| match told(db, saving)? {
            Some(mut row) => {
                row.moved = true;
                save(db, &row)
            }
            None => Ok(()),
        })
    }

    /// The backups that nobody needs any more. After each call [`Client::recovery_forgotten`].
    pub fn recoveries_to_forget(&mut self) -> Result<Vec<Forgetting>> {
        self.store.transaction(|db| {
            let sql = "SELECT relay, place, key FROM old_recoveries";
            db.sql
                .prepare(sql)?
                .query_map([], |row| {
                    Ok((row.get::<_, String>(0)?, row.get(1)?, row.get(2)?))
                })?
                .map(|row| {
                    let (relay, place, key) = row?;
                    Ok(Forgetting {
                        relay: relay.parse().map_err(|_| Error::Damaged)?,
                        place: NameId::from_bytes(place),
                        key: NameKey::from_bytes(key),
                    })
                })
                .collect()
        })
    }

    pub fn recovery_forgotten(&mut self, forgotten: &Forgetting) -> Result<()> {
        self.store.transaction(|db| {
            let sql = "DELETE FROM old_recoveries WHERE place = ?1 AND key = ?2";
            let params = params![forgotten.place.to_bytes(), forgotten.key.to_bytes()];
            db.sql.execute(sql, params)?;
            Ok(())
        })
    }

    /// Whether a relay has, or must have, something to do with this.
    pub fn has_recovery(&mut self) -> Result<bool> {
        self.store.transaction(|db| {
            let sql = "SELECT EXISTS (SELECT 1 FROM old_recoveries)
                       OR EXISTS (SELECT 1 FROM recovery WHERE NOT moved)";
            Ok(db.sql.query_row(sql, [], |row| row.get(0))?)
        })
    }

    /// Becomes the user that `record`, from the global relay, is about. Only possible while
    /// there is nothing here. What the relay must know is then in
    /// [`Client::recovery_to_save`] and [`Client::nickname_to_renew`].
    pub fn recover(&mut self, key: &RecoveryKey, record: &[u8]) -> Result<()> {
        self.store.transaction(|db| {
            let relay = db.global.ok_or(Error::NoUser)?;
            if !devices::is_unused(db)? {
                return Err(Error::InUseAlready);
            }
            let (place, seal) = key.derive(relay)?;
            let backup = Backup::open(record, &seal)?;
            Device::open(db)?.become_again(&backup.secret, super::now())?;
            profile::restore_name(db, &backup.name)?;
            if let Some((name, key, next)) = backup.nickname {
                nickname::recover(db, relay, name, (key, next))?;
            }
            // From now on a lost device can change nothing there.
            save(
                db,
                &Row {
                    relay: relay.clone(),
                    place,
                    seal,
                    key: backup.key,
                    next: Some(NameKey::new()?),
                    saved: None,
                    moved: false,
                },
            )
        })
    }
}

struct Row {
    relay: RelayAddress,
    place: NameId,
    seal: SealKey,
    key: NameKey,
    next: Option<NameKey>,
    saved: Option<[u8; 32]>,
    moved: bool,
}

fn available(db: &Transaction) -> Result<bool> {
    Ok(nickname::user(db)? == User::Registered
        && Device::open(db)?.owner().is_none()
        && !company::is_ours(db)?)
}

fn load(db: &Transaction) -> Result<Option<Row>> {
    let sql = "SELECT relay, place, seal, key, next, saved, moved FROM recovery";
    let row = db.sql.query_row(sql, [], |row| {
        let relay: String = row.get(0)?;
        let next: Option<_> = row.get(4)?;
        let (seal, saved, moved) = (row.get(2)?, row.get(5)?, row.get(6)?);
        let (place, key) = (row.get(1)?, row.get(3)?);
        Ok(relay.parse().map(|relay| Row {
            relay,
            place: NameId::from_bytes(place),
            seal,
            key: NameKey::from_bytes(key),
            next: next.map(NameKey::from_bytes),
            saved,
            moved,
        }))
    });
    row.optional()?.transpose().map_err(|_| Error::Damaged)
}

fn save(db: &Transaction, row: &Row) -> Result<()> {
    let sql = "INSERT OR REPLACE INTO recovery
               (id, relay, place, seal, key, next, saved, moved)
               VALUES (1, ?1, ?2, ?3, ?4, ?5, ?6, ?7)";
    db.sql.execute(
        sql,
        params![
            row.relay.to_string(),
            row.place.to_bytes(),
            row.seal,
            row.key.to_bytes(),
            row.next.map(NameKey::to_bytes),
            row.saved,
            row.moved,
        ],
    )?;
    Ok(())
}

/// The backup as it is now.
fn saving(db: &Transaction, row: &Row) -> Result<Saving> {
    let next = row.next.unwrap_or(row.key);
    let backup = Backup {
        // Whoever opens it finds it already held with this one.
        key: next,
        secret: Device::open(db)?.secret()?,
        nickname: nickname::to_recover(db, &row.relay)?,
        name: profile::load(db)?.name,
    };
    Ok(Saving {
        relay: row.relay.clone(),
        place: row.place,
        key: row.key,
        next,
        record: backup.seal(&row.seal)?,
        hash: sha256(&backup.encode()?)?,
    })
}

/// The row that something was told about, unless there is another meanwhile.
fn told(db: &Transaction, saving: &Saving) -> Result<Option<Row>> {
    let same =
        |row: &Row| row.place == saving.place && row.key == saving.key && row.relay == saving.relay;
    Ok(load(db)?.filter(same))
}

/// Whether someone has used the recovery key on another device.
pub(super) fn has_moved(db: &Transaction) -> Result<bool> {
    Ok(load(db)?.is_some_and(|row| row.moved))
}

/// The user has gone to another relay, and the backup must not stay where it was.
pub(super) fn follow_nickname(db: &Transaction, relay: &RelayAddress) -> Result<()> {
    match load(db)? {
        Some(row) if row.relay != *relay => forget(db),
        _ => Ok(()),
    }
}

/// The key stops working, and the relay must delete the backup, unless another device has it.
pub(super) fn forget(db: &Transaction) -> Result<()> {
    if let Some(row) = load(db)? {
        // It must stay known that the user is elsewhere.
        if row.moved {
            return Ok(());
        }
        let sql = "INSERT OR IGNORE INTO old_recoveries (place, relay, key) VALUES (?1, ?2, ?3)";
        // Either could be the one in use.
        for key in [Some(row.key), row.next].into_iter().flatten() {
            let params = params![row.place.to_bytes(), row.relay.to_string(), key.to_bytes()];
            db.sql.execute(sql, params)?;
        }
    }
    db.sql.execute("DELETE FROM recovery", [])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::nickname::Claim;
    use super::super::profile::Profile;
    use super::*;
    use crate::store::Store;

    fn relay(host: &str) -> RelayAddress {
        RelayAddress::new([1; 32], host).unwrap()
    }

    fn client() -> Client {
        let client = Client::open(Store::in_memory().unwrap()).unwrap();
        client.with_global(relay("a.example")).unwrap()
    }

    fn take(client: &mut Client, name: &str) -> Claim {
        let relay = client.global().unwrap().clone();
        let claim = client.take_nickname(&relay, &name.parse().unwrap());
        let claim = claim.unwrap();
        client.nickname_taken(&claim).unwrap();
        claim
    }

    fn create(client: &mut Client) -> NewRecovery {
        let new = client.new_recovery().unwrap();
        client.recovery_created(&new).unwrap();
        new
    }

    fn update(client: &mut Client) -> Option<Saving> {
        let saving = client.recovery_to_save().unwrap()?;
        client.recovery_saved(&saving).unwrap();
        assert!(client.recovery_to_save().unwrap().is_none());
        Some(saving)
    }

    #[test]
    fn a_new_device_becomes_the_person() {
        let mut lost = client();
        assert_eq!(lost.recovery(), Ok(Recovery::Unavailable));
        assert_eq!(lost.new_recovery().err(), Some(Error::NoUser));
        lost.set_profile_name("Ann").unwrap();
        take(&mut lost, "ann");
        assert_eq!(lost.recovery(), Ok(Recovery::Missing));
        let new = create(&mut lost);
        assert_eq!(lost.recovery(), Ok(Recovery::Ready));
        assert!(lost.recovery_to_save().unwrap().is_none());

        let mut found = client();
        let other = RecoveryKey::new().unwrap();
        let wrong = found.recover(&other, &new.saving.record);
        assert_eq!(wrong, Err(Error::Rejected));
        assert_ne!(found.person(), lost.person());
        found.recover(&new.key, &new.saving.record).unwrap();
        assert_eq!(found.person(), lost.person());
        assert_eq!(found.user(), Ok(User::Registered));
        assert!(matches!(found.profile(), Ok(Profile { name, .. }) if name == "Ann"));
        // The relay gives both to this device only, which holds them with other keys.
        let claim = found.nickname_to_renew().unwrap().unwrap();
        let before = lost.nickname().unwrap().unwrap();
        assert!(claim.name == before.name && claim.key != claim.next);
        let saving = update(&mut found).unwrap();
        assert!(saving.key == new.saving.next && saving.key != saving.next);
        assert!(saving.place == new.saving.place);
        assert_eq!(found.recovery(), Ok(Recovery::Ready));

        // Meanwhile the keys that the relay could have are both in the backup.
        let mut third = client();
        third.recover(&new.key, &saving.record).unwrap();
        let again = third.nickname_to_renew().unwrap().unwrap();
        assert!(again.key == claim.key && again.next == claim.next);
    }

    #[test]
    fn the_backup_follows_what_changes() {
        let mut ann = client();
        take(&mut ann, "ann");
        let key = create(&mut ann).key;
        take(&mut ann, "anna");
        assert!(update(&mut ann).is_some());
        ann.set_profile_name("Anna").unwrap();
        let saving = update(&mut ann).unwrap();
        // The same key holds it, or an answer that is lost would lose it all.
        assert!(saving.key == saving.next);
        // Not for what is not in it.
        ann.set_profile_picture(&[1]).unwrap();
        ann.publish(&relay("a.example")).unwrap();
        assert!(ann.recovery_to_save().unwrap().is_none());
        ann.check_recovery().unwrap();
        assert!(update(&mut ann).is_some());

        let mut found = client();
        found.recover(&key, &saving.record).unwrap();
        let own = found.nickname().unwrap().unwrap();
        assert!(own.here && own.name.as_str() == "anna");
        // What was asked before a change says nothing about it.
        ann.recovery_moved(&saving).unwrap();
        assert_eq!(ann.user(), Ok(User::Moved));
    }

    #[test]
    fn whoever_has_been_replaced_finds_out() {
        let mut lost = client();
        take(&mut lost, "ann");
        let new = create(&mut lost);
        lost.set_profile_name("Ann").unwrap();
        let saving = lost.recovery_to_save().unwrap().unwrap();
        // Of another key, which was thrown away.
        lost.recovery_moved(&NewRecovery { ..new }.saving).unwrap();
        lost.recovery_moved(&saving).unwrap();
        assert_eq!(lost.user(), Ok(User::Moved));
        assert_eq!(lost.recovery(), Ok(Recovery::Unavailable));
        assert!(lost.recovery_to_save().unwrap().is_none());
        // It cannot come back, or two devices would be the same.
        let global = relay("a.example");
        for _ in 0..2 {
            let taken = lost.take_nickname(&global, &"anna".parse().unwrap());
            assert_eq!(taken.err(), Some(Error::NoUser));
            lost.drop_nickname().unwrap();
        }
        assert!(lost.recoveries_to_forget().unwrap().is_empty());
    }

    /// Whoever looks for them must not be led to the device that is lost.
    #[test]
    fn the_nickname_tells_that_the_old_chats_are_over() {
        let mut lost = client();
        take(&mut lost, "ann");
        let new = create(&mut lost);
        let mut found = client();
        found.recover(&new.key, &new.saving.record).unwrap();
        let claim = found.nickname_to_renew().unwrap().unwrap();

        for (began, over) in [(4000, true), (3000, false), (0, false)] {
            let mut bob = client();
            let invite = lost.invite(&relay("a.example")).unwrap();
            bob.accept(&invite, &relay("a.example")).unwrap();
            let queue = bob.chats().unwrap()[0].queue;
            let work = |db: &Transaction| {
                let sql = "UPDATE conversations SET began = began - ?1";
                Ok(db.sql.execute(sql, [began])?)
            };
            bob.store.transaction(work).unwrap();
            let read = |claim: &Claim, bob: &mut Client| {
                bob.read_nickname(&claim.relay, &claim.name, &claim.record)
            };
            let seen = read(&claim, &mut bob).unwrap();
            assert_eq!(seen.chat, (!over).then_some(queue));
            assert_eq!(bob.chats().unwrap()[0].closed, over);
            if over {
                // He can write to her again, and then stays there.
                let relay = relay("a.example");
                let asked = bob.request(&seen.id, &relay, "Bob", "hi").unwrap();
                assert_eq!(read(&claim, &mut bob).unwrap().chat, Some(asked));
            }
        }
    }

    #[test]
    fn old_keys_stop_working() {
        let mut ann = client();
        take(&mut ann, "ann");
        let first = create(&mut ann);
        // One that the relay did not hear about changes nothing.
        ann.new_recovery().unwrap();
        assert!(ann.recoveries_to_forget().unwrap().is_empty());
        let second = create(&mut ann);
        let old = ann.recoveries_to_forget().unwrap();
        assert!(old.len() == 1 && old[0].place == first.saving.place);
        assert!(old[0].key == first.saving.next && ann.has_recovery().unwrap());
        ann.recovery_forgotten(&old[0]).unwrap();
        assert!(ann.recoveries_to_forget().unwrap().is_empty());

        // The same if the user is deleted.
        ann.drop_nickname().unwrap();
        assert_eq!(ann.recovery(), Ok(Recovery::Unavailable));
        assert!(ann.recovery_to_save().unwrap().is_none());
        let old = ann.recoveries_to_forget().unwrap();
        assert!(old.len() == 1 && old[0].place == second.saving.place);
        ann.recovery_forgotten(&old[0]).unwrap();
        assert!(!ann.has_recovery().unwrap());

        // Before the relay has heard of the second key, either could be the one in use.
        let mut found = client();
        found.recover(&first.key, &first.saving.record).unwrap();
        found.drop_nickname().unwrap();
        assert_eq!(found.recoveries_to_forget().unwrap().len(), 2);
    }

    #[test]
    fn on_another_global_relay_another_key_is_needed() {
        let mut ann = Client::open(Store::in_memory().unwrap()).unwrap();
        ann.set_global(Some(&relay("a.example"))).unwrap();
        take(&mut ann, "ann");
        create(&mut ann);
        ann.set_global(Some(&relay("b.example"))).unwrap();
        assert_eq!(ann.user(), Ok(User::Missing));
        take(&mut ann, "ann");
        assert_eq!(ann.recovery(), Ok(Recovery::Missing));
        let old = ann.recoveries_to_forget().unwrap();
        assert!(old.len() == 1 && old[0].relay == relay("a.example"));
    }

    #[test]
    fn only_a_device_without_chats_can_become_someone() {
        let mut lost = client();
        take(&mut lost, "ann");
        let new = create(&mut lost);
        let mut used = client();
        used.invite(&relay("a.example")).unwrap();
        let recovered = used.recover(&new.key, &new.saving.record);
        assert_eq!(recovered, Err(Error::InUseAlready));
        // Without a global relay there is nobody to be.
        let mut client = Client::open(Store::in_memory().unwrap()).unwrap();
        let recovered = client.recover(&new.key, &new.saving.record);
        assert_eq!(recovered, Err(Error::NoUser));
    }
}
