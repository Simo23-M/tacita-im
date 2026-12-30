//! Companies: a badge for the domain they control, and limits on what they can do.
//! See ADR 0023.
//!
//! A company writes only to those who write to it, and a few messages at a time. Its own
//! app respects the limits, and the app on the other side enforces them.

use rusqlite::{OptionalExtension as _, params};

use super::{Client, Event, circles, enqueue, now};
use crate::content::Content;
use crate::device::{ConversationId, Device};
use crate::domain::{self, Domain};
use crate::store::Transaction;
use crate::{Error, Result};

/// How many messages a company may send for each one that it receives.
///
/// Totals are compared, not what came since the last message: the two sides can see
/// messages that cross in a different order, but the company never believes to have more
/// left than it has.
pub const MESSAGES_EACH: u32 = 5;

/// How often to prove the domain again, in seconds. Well before others stop believing it.
const PROVE_AFTER: u64 = 7 * 24 * 60 * 60;

/// The company on the other side of a chat.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Company {
    pub domain: Domain,
    /// Whether the proof is recent. If not, the domain may have changed hands.
    pub proven: bool,
}

impl Client {
    /// The domain that this device speaks for.
    pub fn company(&mut self) -> Result<Option<Domain>> {
        self.store.transaction(|db| {
            let sql = "SELECT domain FROM company";
            let domain: Option<String> = db.sql.query_row(sql, [], |row| row.get(0)).optional()?;
            domain
                .map(|domain| domain.parse().map_err(|_| Error::Damaged))
                .transpose()
        })
    }

    /// The domain to prove again with [`Client::become_company`], if it is time.
    pub fn company_to_prove(&mut self) -> Result<Option<Domain>> {
        let domain = self.company()?;
        self.store.transaction(|db| {
            let sql = "SELECT EXISTS (SELECT 1 FROM company WHERE checked <= ?1)";
            let limit = now().saturating_sub(PROVE_AFTER);
            let due = db.sql.query_row(sql, [limit], |row| row.get(0))?;
            Ok(domain.filter(|_| due))
        })
    }

    /// Makes this the device of a company, or proves its domain again. The others see it
    /// from the next message on.
    pub fn become_company(&mut self, domain: &Domain, proof: &[u8]) -> Result<()> {
        self.store.transaction(|db| {
            // Those of the chats with people who have several devices do not count.
            let sql = "SELECT EXISTS (SELECT 1 FROM groups WHERE kind != 1)";
            if db.sql.query_row(sql, [], |row| row.get(0))? {
                return Err(Error::NoCompanies);
            }
            let identity = Device::open(db)?.identity();
            domain::check(db.verify, domain, proof, &identity, now())?;
            let sql = "SELECT EXISTS (SELECT 1 FROM company WHERE domain = ?1)";
            if !db
                .sql
                .query_row(sql, [domain.to_string()], |row| row.get(0))?
            {
                prove_everywhere(db)?;
            }
            let sql = "INSERT OR REPLACE INTO company (id, domain, proof, checked)
                       VALUES (1, ?1, ?2, ?3)";
            db.sql
                .execute(sql, params![domain.to_string(), proof, now()])?;
            Ok(())
        })
    }

    /// New chats will be those of a person. The others keep the limits, and lose the badge
    /// when its proof gets old.
    pub fn leave_company(&mut self) -> Result<()> {
        self.store.transaction(|db| {
            db.sql.execute("DELETE FROM company", [])?;
            prove_everywhere(db)
        })
    }
}

/// Makes every proof sent so far count as old, without forgetting that it was sent.
fn prove_everywhere(db: &Transaction) -> Result<()> {
    let sql = "UPDATE conversations SET proved = 1 WHERE proved > 0";
    db.sql.execute(sql, [])?;
    Ok(())
}

/// Whether this device is a company's.
pub(super) fn is_ours(db: &Transaction) -> Result<bool> {
    let sql = "SELECT EXISTS (SELECT 1 FROM company)";
    Ok(db.sql.query_row(sql, [], |row| row.get(0))?)
}

/// Whether the other side is, or was, a company.
pub(super) fn is_theirs(db: &Transaction, conversation: &ConversationId) -> Result<bool> {
    let sql = "SELECT company IS NOT NULL FROM conversations WHERE id = ?1";
    Ok(db
        .sql
        .query_row(sql, [conversation.as_bytes()], |row| row.get(0))?)
}

/// Sends the proof, if this device is a company's and the other side has none that is
/// recent. It goes before a message, so that chats without any cause no traffic.
pub(super) fn prove(db: &Transaction, conversation: &ConversationId) -> Result<()> {
    let sql = "SELECT domain, proof FROM company, conversations
               WHERE conversations.id = ?1 AND proved <= ?2 AND checked > proved";
    let limit = now().saturating_sub(PROVE_AFTER);
    let due: Option<(String, Vec<u8>)> = db
        .sql
        .query_row(sql, params![conversation.as_bytes(), limit], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })
        .optional()?;
    let Some((domain, proof)) = due else {
        return Ok(());
    };
    let domain = domain.parse().map_err(|_| Error::Damaged)?;
    enqueue(db, conversation, &Content::Company(domain, proof))?;
    let sql = "UPDATE conversations SET proved = ?2 WHERE id = ?1";
    db.sql
        .execute(sql, params![conversation.as_bytes(), now()])?;
    Ok(())
}

/// The other side says that it is a company.
pub(super) fn proved(
    db: &Transaction,
    conversation: &ConversationId,
    domain: &Domain,
    proof: &[u8],
) -> Result<Event> {
    let peer = circles::peer(db, conversation)?;
    let believed = match domain::check(db.verify, domain, proof, &peer, now()) {
        Ok(until) => until,
        Err(error) if error.blames_the_envelope() => return Ok(Event::Refused(error)),
        Err(error) => return Err(error),
    };
    let sql = "UPDATE conversations SET company = ?2, believed = ?3 WHERE id = ?1";
    db.sql.execute(
        sql,
        params![conversation.as_bytes(), domain.to_string(), believed],
    )?;
    Ok(Event::Company(conversation.clone()))
}

/// How many messages this device may still send before the other side writes, or `None`
/// if there is no limit.
pub(super) fn left_to_us(db: &Transaction, conversation: &ConversationId) -> Result<Option<u32>> {
    let sql = "SELECT proved > 0 OR EXISTS (SELECT 1 FROM company)
               FROM conversations WHERE id = ?1";
    let limited: bool = db
        .sql
        .query_row(sql, [conversation.as_bytes()], |row| row.get(0))
        .optional()?
        .ok_or(Error::UnknownConversation)?;
    if !limited {
        return Ok(None);
    }
    let (ours, theirs) = count(db, conversation)?;
    Ok(Some(left(ours, theirs)))
}

/// Whether the other side may send a message now.
pub(super) fn may_write(db: &Transaction, conversation: &ConversationId) -> Result<bool> {
    let (ours, theirs) = count(db, conversation)?;
    Ok(!is_theirs(db, conversation)? || left(theirs, ours) > 0)
}

/// What remains to a company that has sent some messages and received others.
fn left(sent: u32, received: u32) -> u32 {
    received.saturating_mul(MESSAGES_EACH).saturating_sub(sent)
}

/// The messages in a chat: from this device, and from the other side.
fn count(db: &Transaction, conversation: &ConversationId) -> Result<(u32, u32)> {
    let sql = "SELECT gone_ours + count(*) FILTER (WHERE outgoing),
                      gone_theirs + count(*) FILTER (WHERE NOT outgoing)
               FROM conversations LEFT JOIN messages ON conversation = conversations.id AND NOT note
               WHERE conversations.id = ?1";
    Ok(db.sql.query_row(sql, [conversation.as_bytes()], |row| {
        Ok((row.get(0)?, row.get(1)?))
    })?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::address::RelayAddress;
    use crate::call::CallSecret;
    use crate::client::files::{Direction, Manner, Outcome};
    use crate::domain::{Answer, record_value};
    use crate::store::Store;

    /// Every domain names the identity in the proof, whose signatures never expire.
    fn verify(proof: &[u8], _: &str) -> Result<Answer> {
        Ok(Answer {
            texts: vec![String::from_utf8(proof.to_vec()).unwrap()],
            signed: 0..=u64::MAX,
        })
    }

    fn client() -> Client {
        Client::trusting(Store::in_memory().unwrap(), verify).unwrap()
    }

    fn execute(client: &mut Client, sql: &str) {
        let work = |db: &Transaction| Ok(db.sql.execute_batch(sql)?);
        client.store.transaction(work).unwrap();
    }

    fn become_company(client: &mut Client) {
        let proof = record_value(&client.identity().unwrap());
        let domain = "shop.example".parse().unwrap();
        client.become_company(&domain, proof.as_bytes()).unwrap();
    }

    fn deliver(from: &mut Client, to: &mut Client) -> Vec<Event> {
        let mut events = Vec::new();
        while let Some(envelope) = from.next_to_send(&[]).unwrap() {
            from.sent(envelope.id).unwrap();
            let queue = envelope.to.queue();
            events.extend(to.receive(queue, envelope.id, &envelope.payload).unwrap());
        }
        // They follow every message.
        events.retain(|event| !matches!(event, Event::Arrived(_)));
        events
    }

    /// A company, a person and their chat.
    fn connected() -> (Client, Client, ConversationId) {
        let (mut shop, mut ann) = (client(), client());
        become_company(&mut shop);
        let relay = RelayAddress::new([1; 32], "relay.example").unwrap();
        let invite = shop.invite(&relay).unwrap();
        let conversation = ann.accept(&invite, &relay).unwrap();
        deliver(&mut ann, &mut shop);
        let events = deliver(&mut shop, &mut ann);
        assert!(matches!(events[..], [Event::Company(_)]));
        (shop, ann, conversation)
    }

    #[test]
    fn a_company_with_a_modified_app_cannot_write_more() {
        let (mut shop, mut ann, conversation) = connected();
        // It forgets that it has limits.
        execute(
            &mut shop,
            "DELETE FROM company; UPDATE conversations SET proved = 0",
        );
        let refused = |event: &Event| matches!(event, Event::Refused(Error::MustWait));
        shop.send(&conversation, "Sale!").unwrap();
        let events = deliver(&mut shop, &mut ann);
        assert!(events.len() == 1 && refused(&events[0]));
        // A picture is a message like the others.
        let photo = crate::media::photo();
        shop.send_file(&conversation, photo, b"Sale!", Manner::default())
            .unwrap();
        let sending = shop.next_transfer(Direction::Up, &[]).unwrap().unwrap();
        shop.transferred(&sending, Outcome::Done).unwrap();
        let events = deliver(&mut shop, &mut ann);
        assert!(events.len() == 1 && refused(&events[0]));
        // Not even by calling.
        let secret = CallSecret::new().unwrap();
        shop.start_call(&conversation, &secret).unwrap();
        let events = deliver(&mut shop, &mut ann);
        assert!(events[..] == [Event::Refused(Error::NoCalls)]);
        assert!(ann.history(&conversation, 9).unwrap().is_empty());

        ann.send(&conversation, "hello").unwrap();
        for _ in 0..MESSAGES_EACH + 2 {
            shop.send(&conversation, "Sale!").unwrap();
        }
        let events = deliver(&mut shop, &mut ann);
        let (read, dropped) = events.split_at(MESSAGES_EACH as usize);
        assert!(read.iter().all(|e| matches!(e, Event::Message(..))));
        assert!(dropped.len() == 2 && dropped.iter().all(refused));
    }

    #[test]
    fn an_old_badge_is_shown_as_such_and_the_limits_remain() {
        let (mut shop, mut ann, conversation) = connected();
        let company = |ann: &mut Client| ann.chats().unwrap().remove(0).company.unwrap();
        assert!(company(&mut ann).proven);
        execute(&mut ann, "UPDATE conversations SET believed = 1");
        assert!(!company(&mut ann).proven);
        execute(
            &mut shop,
            "DELETE FROM company; UPDATE conversations SET proved = 0",
        );
        shop.send(&conversation, "Sale!").unwrap();
        let events = deliver(&mut shop, &mut ann);
        assert!(events[..] == [Event::Refused(Error::MustWait)]);
    }

    #[test]
    fn the_domain_is_proved_again_every_week() {
        let (mut shop, mut ann, conversation) = connected();
        ann.send(&conversation, "hello").unwrap();
        deliver(&mut ann, &mut shop);
        assert_eq!(shop.company_to_prove(), Ok(None));
        let week_ago = now() - PROVE_AFTER;
        execute(
            &mut shop,
            &format!(
                "UPDATE company SET checked = {week_ago};
                 UPDATE conversations SET proved = {week_ago}"
            ),
        );
        assert_eq!(shop.company_to_prove(), shop.company());
        assert!(shop.company_to_prove().unwrap().is_some());
        // The proof is still the one that Ann has: sending it would say nothing new.
        shop.send(&conversation, "one").unwrap();
        assert_eq!(deliver(&mut shop, &mut ann).len(), 1);

        become_company(&mut shop);
        assert_eq!(shop.company_to_prove(), Ok(None));
        shop.send(&conversation, "two").unwrap();
        let events = deliver(&mut shop, &mut ann);
        assert!(matches!(
            events[..],
            [Event::Company(_), Event::Message(..)]
        ));
        shop.send(&conversation, "three").unwrap();
        assert_eq!(deliver(&mut shop, &mut ann).len(), 1);
    }
}
