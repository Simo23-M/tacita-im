//! Two people in a chat, without a relay.

use tacita_core::client::{Chat, Client, Event};
use tacita_core::device::ConversationId;
use tacita_core::domain::Answer;
use tacita_core::store::Store;
use tacita_core::{Error, Result};

use super::relay;

/// A proof is `name value`, and is signed from 1970 to the year 9999.
pub fn verify(proof: &[u8], name: &str) -> Result<Answer> {
    let text = std::str::from_utf8(proof).map_err(|_| Error::Malformed)?;
    let (proven, value) = text.split_once(' ').ok_or(Error::Malformed)?;
    let texts = (proven == name).then(|| value.to_owned());
    Ok(Answer {
        texts: texts.into_iter().collect(),
        signed: 0..=253_402_300_799,
    })
}

pub fn client() -> Client {
    Client::trusting(Store::in_memory().unwrap(), verify).unwrap()
}

/// Delivers everything that `from` wants to send to `to`, and returns what it caused.
pub fn deliver(from: &mut Client, to: &mut Client) -> Vec<Event> {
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

/// Makes `guest` accept an invite of `host`, and delivers what follows.
pub fn connect(host: &mut Client, guest: &mut Client) -> ConversationId {
    let invite = host.invite(&relay("relay.example")).unwrap();
    let conversation = guest.accept(&invite, &relay("relay.example")).unwrap();
    deliver(guest, host);
    deliver(host, guest);
    conversation
}

pub fn chat(client: &mut Client, conversation: &ConversationId) -> Chat {
    let mut chats = client.chats().unwrap().into_iter();
    let found = chats.find(|chat| chat.conversation.as_ref() == Some(conversation));
    found.unwrap()
}
