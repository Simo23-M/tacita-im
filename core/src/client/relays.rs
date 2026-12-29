//! The relays to propose when a new chat, group or public id needs one. See ADR 0037.
//!
//! Chats never move: each stays on the relay where it began, whatever happens here.

use rusqlite::params;

use super::Client;
use crate::Result;
use crate::address::RelayAddress;
use crate::store::Transaction;

/// Those that everyone finds here from the beginning, the first to propose first. Their
/// addresses are what a relay prints when it starts.
///
/// Whoever removes one does not find it again.
const BUILT_IN: &[&str] = &[];

/// A relay that can be proposed.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct KnownRelay {
    pub address: RelayAddress,
    /// How many chats of this device are there.
    pub chats: u32,
    /// Whether it came with the app.
    pub built_in: bool,
}

impl Client {
    /// The relays that this device knows. The first is the one to propose.
    pub fn relays(&mut self) -> Result<Vec<KnownRelay>> {
        self.store.transaction(|db| {
            let sql = "SELECT address,
                              (SELECT count(*) FROM mailboxes WHERE relay = address
                               AND NOT blocked AND queue NOT IN (SELECT mailbox FROM inner_mailboxes))
                       FROM relays WHERE NOT hidden ORDER BY main DESC, number";
            db.sql
                .prepare(sql)?
                .query_map([], |row| Ok((row.get::<_, String>(0)?, row.get(1)?)))?
                .map(|row| {
                    let (address, chats) = row?;
                    Ok(KnownRelay {
                        built_in: BUILT_IN.contains(&address.as_str()),
                        address: address.parse().map_err(|_| crate::Error::Damaged)?,
                        chats,
                    })
                })
                .collect()
        })
    }

    /// Adds a relay to those known, also if it had been removed.
    pub fn add_relay(&mut self, relay: &RelayAddress) -> Result<()> {
        self.store.transaction(|db| {
            let sql = "INSERT INTO relays (address) VALUES (?1)
                       ON CONFLICT DO UPDATE SET hidden = 0";
            db.sql.execute(sql, [relay.to_string()])?;
            Ok(())
        })
    }

    /// No longer proposes a relay. The chats that are there go on.
    pub fn remove_relay(&mut self, relay: &RelayAddress) -> Result<()> {
        self.store.transaction(|db| {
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

/// Adds those that come with the app, except the ones already seen.
pub(super) fn add_built_in(db: &Transaction) -> Result<()> {
    BUILT_IN.iter().try_for_each(|address| note(db, address))
}

/// Remembers a relay that has just been used. If its owner had removed it, it stays so.
pub(super) fn used(db: &Transaction, relay: &RelayAddress) -> Result<()> {
    note(db, &relay.to_string())
}

fn note(db: &Transaction, address: &str) -> Result<()> {
    let sql = "INSERT OR IGNORE INTO relays (address) VALUES (?1)";
    db.sql.execute(sql, params![address])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_relays_that_come_with_the_app_are_valid() {
        for address in BUILT_IN {
            assert!(address.parse::<RelayAddress>().is_ok(), "{address}");
        }
    }
}
