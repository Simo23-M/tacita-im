//! Finding what was said. The texts are read one by one when someone searches: an index
//! would be a second copy of all of them, also of those that must disappear.

use unicode_normalization::UnicodeNormalization as _;
use unicode_normalization::char::is_combining_mark;

use super::{Client, Message, queue_of, read_until};
use crate::address::QueueId;
use crate::content::Content;
use crate::device::ConversationId;
use crate::{Error, Result};

/// A message that contains what someone was looking for.
pub struct Found {
    /// Its chat.
    pub queue: QueueId,
    pub message: Message,
}

impl Client {
    /// The last `limit` messages with all these words, or the beginning of them, from the most
    /// recent: in one chat, or in all. Capital letters and accents make no difference.
    pub fn search(
        &mut self,
        text: &str,
        only: Option<&ConversationId>,
        limit: usize,
    ) -> Result<Vec<Found>> {
        let folded = fold(text);
        let words: Vec<&str> = folded.split_whitespace().collect();
        if words.is_empty() {
            return Ok(Vec::new());
        }
        self.store.transaction(|db| {
            let sql = "SELECT number, conversation, content FROM messages
                       WHERE NOT note AND (?1 IS NULL OR conversation = ?1)
                       ORDER BY number DESC";
            let mut statement = db.sql.prepare(sql)?;
            let mut rows = statement.query([only.map(ConversationId::as_bytes)])?;
            let mut found = Vec::new();
            while found.len() < limit
                && let Some(row) = rows.next()?
            {
                let content = row.get_ref(2)?.as_blob().map_err(|_| Error::Damaged)?;
                let content = Content::decode(content).map_err(|_| Error::Damaged)?;
                let Some(said) = words_of(&content) else {
                    continue;
                };
                let said = fold(&said);
                if words.iter().all(|word| said.contains(word)) {
                    let chat = ConversationId::from_bytes(row.get(1)?);
                    let message = read_until(db, &chat, row.get(0)?, 1)?.pop();
                    found.push(Found {
                        queue: queue_of(db, &chat)?,
                        message: message.ok_or(Error::Damaged)?,
                    });
                }
            }
            Ok(found)
        })
    }
}

/// What can be read in a message, if anything.
fn words_of(content: &Content) -> Option<String> {
    match content.body() {
        Content::Text(text) => Some(text.clone()),
        Content::Media(media) => Some(format!("{} {}", media.about.caption, media.about.name)),
        Content::Poll(poll) => Some(format!("{} {}", poll.question(), poll.options().join(" "))),
        _ => None,
    }
}

fn fold(text: &str) -> String {
    let marks = |c: &char| !is_combining_mark(*c);
    text.nfkd()
        .filter(marks)
        .flat_map(char::to_lowercase)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capitals_and_accents_make_no_difference() {
        assert_eq!(fold("È Così, Ça ẞ"), fold("e COSI, ca ß"));
        assert_eq!(fold("ﬁne"), "fine");
        assert_ne!(fold("pero"), fold("pera"));
    }
}
