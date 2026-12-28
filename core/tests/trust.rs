//! Comparing codes, and blocking.

mod common;
#[path = "common/pair.rs"]
mod pair;

use common::relay;
use pair::{chat, client, connect, deliver};
use tacita_core::Error;
use tacita_core::address::QueueId;
use tacita_core::client::Event;

#[test]
fn each_side_verifies_the_other_by_showing_a_code() {
    let (mut ann, mut bob) = (client(), client());
    let conversation = connect(&mut ann, &mut bob);
    assert!(!chat(&mut ann, &conversation).verified);
    let shown = ann.comparison(&conversation).unwrap();
    assert_eq!(bob.compare(&conversation, &shown), Ok(true));
    assert!(chat(&mut bob, &conversation).verified);
    // Only for the one who looked.
    assert!(!chat(&mut ann, &conversation).verified);

    bob.set_verified(&conversation, false).unwrap();
    assert!(!chat(&mut bob, &conversation).verified);
    bob.set_verified(&conversation, true).unwrap();
    bob.set_verified(&conversation, true).unwrap();
    assert!(chat(&mut bob, &conversation).verified);
}

#[test]
fn a_code_that_does_not_match_verifies_nobody() {
    let (mut ann, mut bob, mut eve) = (client(), client(), client());
    let conversation = connect(&mut ann, &mut bob);
    let with_eve = connect(&mut eve, &mut ann);
    // Ann shows the code of her chat with Eve: she is Ann, but does not mean Bob.
    let shown = ann.comparison(&with_eve).unwrap();
    assert_eq!(bob.compare(&conversation, &shown), Ok(false));
    let shown = eve.comparison(&with_eve).unwrap();
    assert_eq!(bob.compare(&conversation, &shown), Ok(false));
    // Eve also knows Bob, who takes her chat for Ann's: this is how someone in between
    // is found out.
    let eve_and_bob = connect(&mut eve, &mut bob);
    let shown = eve.comparison(&eve_and_bob).unwrap();
    assert_eq!(bob.compare(&conversation, &shown), Ok(false));
    // Bob's own code, seen in a mirror.
    let shown = bob.comparison(&conversation).unwrap();
    assert_eq!(bob.compare(&conversation, &shown), Ok(false));
    for text in [
        "",
        "tacita-check:",
        "tacita-check:00:0g",
        "https://x.example",
    ] {
        assert_eq!(bob.compare(&conversation, text), Err(Error::Malformed));
    }
    assert!(!chat(&mut bob, &conversation).verified);
}

#[test]
fn it_counts_for_the_person_as_long_as_there_is_a_chat() {
    let (mut ann, mut bob) = (client(), client());
    let first = connect(&mut ann, &mut bob);
    ann.set_verified(&first, true).unwrap();
    let second = connect(&mut ann, &mut bob);
    assert!(chat(&mut ann, &second).verified);
    let queue = chat(&mut ann, &first).queue;
    ann.delete_chat(queue).unwrap();
    assert!(chat(&mut ann, &second).verified);
    let queue = chat(&mut ann, &second).queue;
    ann.delete_chat(queue).unwrap();
    // Nothing is left to say that Ann knows Bob.
    let third = connect(&mut ann, &mut bob);
    assert!(!chat(&mut ann, &third).verified);
}

#[test]
fn a_blocked_person_cannot_write_and_the_messages_remain() {
    let (mut ann, mut bob) = (client(), client());
    let conversation = connect(&mut ann, &mut bob);
    bob.send(&conversation, "hello").unwrap();
    deliver(&mut bob, &mut ann);
    bob.send(&conversation, "on its way").unwrap();

    let queue = chat(&mut ann, &conversation).queue;
    ann.block(queue).unwrap();
    let blocked = chat(&mut ann, &conversation);
    assert!(blocked.closed && blocked.blocked);
    assert_eq!(ann.history(&conversation, 9).unwrap().len(), 1);
    assert_eq!(ann.send(&conversation, "x"), Err(Error::Closed));
    // It no longer asks the relay for messages, and has the queue deleted.
    assert!(ann.mailboxes().unwrap().is_empty());
    assert_eq!(ann.receives_on(queue), Ok(false));
    assert_eq!(ann.queues_to_delete().unwrap().len(), 1);
    assert!(deliver(&mut bob, &mut ann).is_empty());
    assert_eq!(ann.history(&conversation, 9).unwrap().len(), 1);

    let events = deliver(&mut ann, &mut bob);
    assert!(matches!(events[..], [Event::Closed(_)]));
    let closed = chat(&mut bob, &conversation);
    assert!(closed.closed && !closed.blocked);
    assert_eq!(bob.send(&conversation, "why?"), Err(Error::Closed));

    // Again, and then for good.
    ann.block(queue).unwrap();
    ann.delete_chat(queue).unwrap();
    assert_eq!(ann.unsent(), Ok(0));
    assert_eq!(ann.queues_to_delete().unwrap().len(), 1);
    assert!(ann.chats().unwrap().is_empty());
}

#[test]
fn only_chats_between_two_people_can_be_blocked() {
    let mut ann = client();
    let unknown = QueueId::random().unwrap();
    assert_eq!(ann.block(unknown), Err(Error::UnknownConversation));
    let at = relay("relay.example");
    let group = ann.create_group(&at, "Trip", "Ann").unwrap();
    assert_eq!(ann.block(group), Err(Error::UnknownConversation));
    let invite = ann.invite(&at).unwrap().destination.address().queue();
    assert_eq!(ann.block(invite), Err(Error::UnknownConversation));
}
