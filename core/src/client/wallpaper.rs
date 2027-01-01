//! What is behind the messages of a chat: one that comes with the app, or a photo. It stays
//! on this device, and nobody is told. See ADR 0048.

use rusqlite::{OptionalExtension as _, params};

use super::Client;
use super::profile::PictureTag;
use crate::address::QueueId;
use crate::hash::sha256;
use crate::store::Transaction;
use crate::{Error, Result};

/// How many bytes a photo can have.
pub const MAX_WALLPAPER: usize = 1024 * 1024;

/// How long the name of a design can be.
const MAX_DESIGN: usize = 32;

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Wallpaper {
    /// Its name. Only the screens know what it looks like.
    Design(String),
    /// Says which photo it is, without the photo: see [`Client::wallpaper_photo`].
    Photo(PictureTag),
}

impl Client {
    /// Puts a design behind the messages of a chat, or nothing.
    pub fn set_wallpaper(&mut self, queue: QueueId, design: Option<&str>) -> Result<()> {
        if design.is_some_and(|design| design.len() > MAX_DESIGN) {
            return Err(Error::TooLong);
        }
        self.store.transaction(|db| {
            check(db, queue)?;
            forget(db, queue)?;
            if let Some(design) = design {
                let sql = "INSERT INTO wallpapers (mailbox, design) VALUES (?1, ?2)";
                db.sql.execute(sql, params![queue.to_bytes(), design])?;
            }
            Ok(())
        })
    }

    /// Puts a photo, a JPEG, behind the messages of a chat.
    pub fn set_wallpaper_photo(&mut self, queue: QueueId, photo: &[u8]) -> Result<()> {
        if photo.len() > MAX_WALLPAPER {
            return Err(Error::TooLong);
        }
        let hash = sha256(photo)?;
        let tag: PictureTag = *hash.first_chunk().expect("a hash is longer");
        self.store.transaction(|db| {
            check(db, queue)?;
            forget(db, queue)?;
            let sql = "INSERT INTO wallpapers (mailbox, tag, photo) VALUES (?1, ?2, ?3)";
            db.sql.execute(sql, params![queue.to_bytes(), tag, photo])?;
            Ok(())
        })
    }

    /// The photo behind the messages of a chat, if there is one.
    pub fn wallpaper_photo(&mut self, queue: QueueId) -> Result<Option<Vec<u8>>> {
        self.store.transaction(|db| {
            let sql = "SELECT photo FROM wallpapers WHERE mailbox = ?1 AND photo IS NOT NULL";
            let row = |row: &rusqlite::Row| row.get(0);
            Ok(db.sql.query_row(sql, [queue.to_bytes()], row).optional()?)
        })
    }
}

/// From the columns of the table, both missing if there is none.
pub(super) fn read(design: Option<String>, tag: Option<PictureTag>) -> Option<Wallpaper> {
    design.map(Wallpaper::Design).or(tag.map(Wallpaper::Photo))
}

fn check(db: &Transaction, queue: QueueId) -> Result<()> {
    let sql = "SELECT 1 FROM mailboxes WHERE queue = ?1";
    let found = db
        .sql
        .query_row(sql, [queue.to_bytes()], |_| Ok(()))
        .optional()?;
    found.ok_or(Error::UnknownConversation)
}

fn forget(db: &Transaction, queue: QueueId) -> Result<()> {
    let sql = "DELETE FROM wallpapers WHERE mailbox = ?1";
    db.sql.execute(sql, [queue.to_bytes()])?;
    Ok(())
}
