//! How the two sides of a conversation introduce themselves.

mod common;

use common::relay;
use tacita_core::Error;
use tacita_core::address::QueueId;
use tacita_core::client::{Client, Event};
use tacita_core::store::Store;

fn client() -> Client {
    Client::open(Store::in_memory().unwrap()).unwrap()
}

fn queue(client: &mut Client) -> QueueId {
    client.chats().unwrap()[0].queue
}

fn introduce(client: &mut Client, name: &str) {
    let queue = queue(client);
    client.introduce(queue, name).unwrap();
}

/// The name that the other side has given.
fn sees(client: &mut Client) -> String {
    client.chats().unwrap().remove(0).peer_name
}

/// Delivers everything that `from` wants to send, and returns what it caused.
fn deliver(from: &mut Client, to: &mut Client) -> Vec<Event> {
    let mut events = Vec::new();
    while let Some(envelope) = from.next_to_send(&[]).unwrap() {
        from.sent(envelope.id).unwrap();
        let queue = envelope.to.queue();
        events.extend(to.receive(queue, envelope.id, &envelope.payload).unwrap());
    }
    events
}

/// Bob has accepted Alice's invite, and nothing has been delivered yet.
fn accepted(alice_name: &str, bob_name: &str) -> (Client, Client) {
    let (mut alice, mut bob) = (client(), client());
    let invite = alice.invite(&relay("relay.example")).unwrap();
    introduce(&mut alice, alice_name);
    bob.accept(&invite, &relay("relay.example")).unwrap();
    introduce(&mut bob, bob_name);
    (alice, bob)
}

#[test]
fn each_side_learns_the_name_of_the_other() {
    let (mut alice, mut bob) = accepted("Alice", "Bob");
    let events = deliver(&mut bob, &mut alice);
    assert!(matches!(events[..], [Event::Connected(_), Event::Named(_)]));
    assert_eq!(sees(&mut alice), "Bob");
    let events = deliver(&mut alice, &mut bob);
    assert!(matches!(events[..], [Event::Named(_)]));
    assert_eq!(sees(&mut bob), "Alice");
    // It is not a message.
    assert!(bob.chats().unwrap()[0].last.is_none());
    assert_eq!(bob.chats().unwrap()[0].unread, 0);
}

#[test]
fn a_name_is_optional() {
    let (mut alice, mut bob) = accepted("", " ");
    let events = deliver(&mut bob, &mut alice);
    assert!(matches!(events[..], [Event::Connected(_)]));
    let answer = alice.next_to_send(&[]).unwrap().unwrap();
    alice.sent(answer.id).unwrap();
    let event = bob.receive(answer.to.queue(), answer.id, &answer.payload);
    assert!(matches!(event, Ok(Some(Event::Arrived(_)))));
    assert_eq!(alice.unsent(), Ok(0));
    assert_eq!(bob.chats().unwrap()[0].own_name, "");
}

#[test]
fn a_name_can_change_and_is_sent_once() {
    let (mut alice, mut bob) = accepted("Alice", "Bob");
    deliver(&mut bob, &mut alice);
    deliver(&mut alice, &mut bob);
    introduce(&mut bob, "Bob");
    assert_eq!(bob.unsent(), Ok(0));
    introduce(&mut bob, "Roberto");
    deliver(&mut bob, &mut alice);
    assert_eq!(sees(&mut alice), "Roberto");
    // Also taken back.
    introduce(&mut bob, "");
    deliver(&mut bob, &mut alice);
    assert_eq!(sees(&mut alice), "");
}

#[test]
fn a_private_name_is_kept_and_never_sent() {
    let (mut alice, mut bob) = accepted("Alice", "Bob");
    let chat = queue(&mut alice);
    alice.rename(chat, "the plumber").unwrap();
    deliver(&mut bob, &mut alice);
    deliver(&mut alice, &mut bob);
    assert_eq!(alice.chats().unwrap()[0].name, "the plumber");
    assert_eq!(sees(&mut bob), "Alice");
}

#[test]
fn introducing_oneself_needs_a_chat_but_not_a_connected_one() {
    let (mut alice, mut bob) = accepted("Alice", "Bob");
    let unknown = QueueId::random().unwrap();
    assert_eq!(
        alice.introduce(unknown, "Alice"),
        Err(Error::UnknownConversation)
    );
    // Joined, but still without an address to write to.
    let welcome = bob.next_to_send(&[]).unwrap().unwrap();
    bob.sent(welcome.id).unwrap();
    let chat = queue(&mut alice);
    alice.receive(chat, welcome.id, &welcome.payload).unwrap();
    introduce(&mut alice, "Alicia");
    deliver(&mut bob, &mut alice);
    deliver(&mut alice, &mut bob);
    assert_eq!(sees(&mut bob), "Alicia");

    let chat = queue(&mut bob);
    bob.delete_chat(chat).unwrap();
    deliver(&mut bob, &mut alice);
    introduce(&mut alice, "Alice");
    assert_eq!(alice.unsent(), Ok(0));
}
