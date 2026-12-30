//! Knowing that a message has arrived, and answering one.

mod common;
#[path = "common/pair.rs"]
mod pair;

use common::relay;
use pair::{chat, client, connect};
use tacita_core::Error;
use tacita_core::client::files::Manner;
use tacita_core::client::{Client, Event, Message};
use tacita_core::content::Content;
use tacita_core::delivery::Envelope;
use tacita_core::device::ConversationId;
use tacita_core::domain::record_value;

/// Everything `from` wants to send, already on its way.
fn sent_by(from: &mut Client) -> Vec<Envelope> {
    std::iter::from_fn(|| {
        let envelope = from.next_to_send(&[]).unwrap()?;
        from.sent(envelope.id).unwrap();
        Some(envelope)
    })
    .collect()
}

fn receive(to: &mut Client, envelopes: &[Envelope]) -> Vec<Event> {
    let events = envelopes.iter().map(|envelope| {
        let queue = envelope.to.queue();
        to.receive(queue, envelope.id, &envelope.payload).unwrap()
    });
    events.flatten().collect()
}

fn last(client: &mut Client, conversation: &ConversationId) -> Message {
    client.history(conversation, 1).unwrap().pop().unwrap()
}

#[test]
fn a_message_is_on_its_way_then_sent_then_arrived() {
    let (mut ann, mut bob) = (client(), client());
    let chat = connect(&mut ann, &mut bob);
    ann.send(&chat, "ciao").unwrap();
    let message = last(&mut ann, &chat);
    assert!(message.waiting && message.arrived == Some(false));

    let envelopes = sent_by(&mut ann);
    let message = last(&mut ann, &chat);
    assert!(!message.waiting && message.arrived == Some(false));

    receive(&mut bob, &envelopes);
    let receipt = sent_by(&mut bob);
    let events = receive(&mut ann, &receipt);
    assert!(matches!(&events[..], [Event::Arrived(id)] if *id == chat));
    assert_eq!(last(&mut ann, &chat).arrived, Some(true));
    // What one receives says nothing, and nobody confirms a receipt.
    assert_eq!(last(&mut bob, &chat).arrived, None);
    assert!(sent_by(&mut ann).is_empty() && sent_by(&mut bob).is_empty());
    assert_eq!(ann.chats().unwrap()[0].unread, 0);
}

#[test]
fn receipts_of_several_messages_leave_together() {
    let (mut ann, mut bob) = (client(), client());
    let chat = connect(&mut ann, &mut bob);
    for number in 0..150 {
        ann.send(&chat, &number.to_string()).unwrap();
    }
    receive(&mut bob, &sent_by(&mut ann));
    let receipts = sent_by(&mut bob);
    assert_eq!(receipts.len(), 2);
    receive(&mut ann, &receipts);
    let history = ann.history(&chat, 1000).unwrap();
    assert!(history.iter().all(|message| message.arrived == Some(true)));
}

#[test]
fn whoever_does_not_want_to_confirm_does_not() {
    let (mut ann, mut bob) = (client(), client());
    let chat = connect(&mut ann, &mut bob);
    ann.send(&chat, "one").unwrap();
    receive(&mut bob, &sent_by(&mut ann));
    // Not even what was still to be confirmed.
    bob.set_receipts(false).unwrap();
    ann.send(&chat, "two").unwrap();
    receive(&mut bob, &sent_by(&mut ann));
    assert!(sent_by(&mut bob).is_empty());
    bob.set_receipts(true).unwrap();
    ann.send(&chat, "three").unwrap();
    receive(&mut bob, &sent_by(&mut ann));
    receive(&mut ann, &sent_by(&mut bob));
    let arrived = ann.history(&chat, 3).unwrap();
    let arrived: Vec<_> = arrived.iter().map(|message| message.arrived).collect();
    assert_eq!(arrived, [Some(false), Some(false), Some(true)]);
}

#[test]
fn a_company_is_not_told_that_its_messages_arrive() {
    let (mut shop, mut ann) = (client(), client());
    let domain: tacita_core::domain::Domain = "shop.example".parse().unwrap();
    let value = record_value(&shop.identity().unwrap());
    let proof = format!("{} {value}", domain.record_name());
    shop.become_company(&domain, proof.as_bytes()).unwrap();
    let chat = connect(&mut shop, &mut ann);
    ann.send(&chat, "hello").unwrap();
    receive(&mut shop, &sent_by(&mut ann));
    receive(&mut ann, &sent_by(&mut shop));
    assert_eq!(last(&mut ann, &chat).arrived, Some(true));
    shop.send(&chat, "good morning").unwrap();
    receive(&mut ann, &sent_by(&mut shop));
    assert!(sent_by(&mut ann).is_empty());
}

#[test]
fn receipts_for_a_chat_that_is_gone_disappear() {
    let (mut ann, mut bob) = (client(), client());
    let chat = connect(&mut ann, &mut bob);
    ann.send(&chat, "ciao").unwrap();
    let queue = self::chat(&mut ann, &chat).queue;
    ann.delete_chat(queue).unwrap();
    receive(&mut bob, &sent_by(&mut ann));
    assert!(bob.chats().unwrap()[0].closed);
    assert!(sent_by(&mut bob).is_empty());

    let chat = connect(&mut ann, &mut bob);
    ann.send(&chat, "ciao").unwrap();
    receive(&mut bob, &sent_by(&mut ann));
    let queue = self::chat(&mut bob, &chat).queue;
    bob.delete_chat(queue).unwrap();
    // Only the news that it is closed.
    assert_eq!(sent_by(&mut bob).len(), 1);
}

#[test]
fn the_text_of_a_request_has_arrived_only_when_it_is_accepted() {
    let (mut ann, mut bob) = (client(), client());
    let id = bob.publish(&relay("relay.example")).unwrap();
    let queue = ann
        .request(&id, &relay("relay.example"), "Ann", "Posso?")
        .unwrap();
    receive(&mut bob, &sent_by(&mut ann));
    assert!(sent_by(&mut bob).is_empty());
    let draft = ann.drafts(queue).unwrap().pop().unwrap();
    assert_eq!((draft.arrived, draft.id), (Some(false), None));

    let number = bob.strangers().unwrap()[0].number;
    bob.accept_stranger(number).unwrap();
    receive(&mut ann, &sent_by(&mut bob));
    let chat = ann.chats().unwrap()[0].conversation.clone().unwrap();
    assert_eq!(last(&mut ann, &chat).arrived, Some(true));
    // It can be answered like any other.
    let first = last(&mut bob, &chat);
    bob.reply(&chat, first.number, "Certo").unwrap();
    receive(&mut ann, &sent_by(&mut bob));
    let answered = last(&mut ann, &chat).content.answers().unwrap();
    let found = ann.find(&chat, answered).unwrap().unwrap();
    assert!(found.outgoing && found.content == Content::Text("Posso?".into()));
}

#[test]
fn an_answer_says_the_same_message_on_both_sides() {
    let (mut ann, mut bob) = (client(), client());
    let chat = connect(&mut ann, &mut bob);
    for text in ["cinema o teatro?", "cinema o teatro?", "altro"] {
        ann.send(&chat, text).unwrap();
    }
    receive(&mut bob, &sent_by(&mut ann));
    let second = &bob.history(&chat, 3).unwrap()[1];
    bob.reply(&chat, second.number, "teatro").unwrap();
    receive(&mut ann, &sent_by(&mut bob));

    let answer = last(&mut ann, &chat);
    assert!(*answer.content.body() == Content::Text("teatro".into()));
    assert_eq!(ann.chats().unwrap()[0].unread, 1);
    let found = ann.find(&chat, answer.content.answers().unwrap());
    let found = found.unwrap().unwrap();
    // The second of two that say the same.
    assert_eq!(found.number, ann.history(&chat, 4).unwrap()[1].number);
    assert!(found.outgoing);

    // An answer can be answered, also by who wrote it.
    ann.reply(&chat, answer.number, "va bene").unwrap();
    receive(&mut bob, &sent_by(&mut ann));
    let answer = last(&mut bob, &chat).content.answers().unwrap();
    let found = bob.find(&chat, answer).unwrap().unwrap();
    assert!(found.outgoing && *found.content.body() == Content::Text("teatro".into()));
}

#[test]
fn only_messages_of_the_same_chat_can_be_answered() {
    let (mut ann, mut bob, mut eve) = (client(), client(), client());
    let (chat, other) = (connect(&mut ann, &mut bob), connect(&mut ann, &mut eve));
    ann.send(&chat, "segreto").unwrap();
    let secret = last(&mut ann, &chat);
    let wrong = Err(Error::CannotAnswer);
    assert_eq!(ann.reply(&other, secret.number, "x"), wrong);
    assert_eq!(ann.reply(&chat, 999, "x"), wrong);
    assert_eq!(ann.unsent(), Ok(1));
    assert!(ann.find(&other, secret.id.unwrap()).unwrap().is_none());
    // One whose file is still leaving has no id yet.
    let about = tacita_core::media::About {
        kind: tacita_core::media::Kind::Photo,
        format: tacita_core::media::Format::Jpeg,
        width: 1,
        height: 1,
        duration: 0,
        preview: Vec::new(),
        caption: String::new(),
        name: String::new(),
    };
    ann.send_file(&chat, about, b"x", Manner::default())
        .unwrap();
    let photo = last(&mut ann, &chat);
    assert_eq!(ann.reply(&chat, photo.number, "x"), wrong);
}
