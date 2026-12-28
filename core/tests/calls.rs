//! What the core does about calls. The calls themselves are tested with the network.

mod common;
#[path = "common/pair.rs"]
mod pair;

use common::relay;
use pair::{chat, client, connect, deliver};
use tacita_core::Error;
use tacita_core::call::{CallSecret, Side};
use tacita_core::client::calls::IncomingCall;
use tacita_core::client::{Client, Event};
use tacita_core::content::{CallOutcome, Content};
use tacita_core::device::ConversationId;
use tacita_core::domain::record_value;

fn receive(from: &mut Client, to: &mut Client) -> IncomingCall {
    match deliver(from, to).pop() {
        Some(Event::Call(_, call)) => call,
        _ => panic!("no call has arrived"),
    }
}

/// How the calls in the history went, and whether this device made them.
fn calls(client: &mut Client, conversation: &ConversationId) -> Vec<(bool, CallOutcome)> {
    let history = client.history(conversation, 100).unwrap().into_iter();
    let outcome = |content| match content {
        Content::CallRecord(outcome) => Some(outcome),
        _ => None,
    };
    history
        .filter_map(|message| Some((message.outgoing, outcome(message.content)?)))
        .collect()
}

fn become_company(client: &mut Client) {
    let proof = format!(
        "_tacita.shop.example {}",
        record_value(&client.identity().unwrap())
    );
    let domain = "shop.example".parse().unwrap();
    client.become_company(&domain, proof.as_bytes()).unwrap();
}

#[test]
fn a_call_reaches_the_other_side_with_its_secret() {
    let (mut alice, mut bob) = (client(), client());
    let conversation = connect(&mut alice, &mut bob);
    assert_eq!(alice.call_relay(&conversation), Ok(relay("relay.example")));
    let secret = CallSecret::new().unwrap();
    let ours = alice.start_call(&conversation, &secret).unwrap();
    let theirs = receive(&mut alice, &mut bob);
    assert!(theirs.secret == secret && theirs.relay == relay("relay.example"));
    let mut caller = secret.cipher(Side::Caller).unwrap();
    let mut callee = theirs.secret.cipher(Side::Callee).unwrap();
    let packet = caller.seal(b"ciao").unwrap();
    assert_eq!(callee.open(&packet).unwrap().1, b"ciao");

    // Until someone answers it is a missed call, even if the program ends now.
    assert_eq!(chat(&mut alice, &conversation).unread, 0);
    assert_eq!(chat(&mut bob, &conversation).unread, 1);
    let outcome = CallOutcome::Answered(65);
    alice.call_ended(ours, outcome).unwrap();
    bob.call_ended(theirs.record, outcome).unwrap();
    assert_eq!(calls(&mut alice, &conversation), [(true, outcome)]);
    assert_eq!(calls(&mut bob, &conversation), [(false, outcome)]);
    assert_eq!(chat(&mut bob, &conversation).unread, 0);
}

#[test]
fn only_missed_calls_ask_for_attention() {
    let (mut alice, mut bob) = (client(), client());
    let conversation = connect(&mut alice, &mut bob);
    let outcomes = [
        (CallOutcome::Unanswered, 1),
        (CallOutcome::Declined, 0),
        (CallOutcome::Busy, 0),
    ];
    for (outcome, unread) in outcomes {
        let secret = CallSecret::new().unwrap();
        let ours = alice.start_call(&conversation, &secret).unwrap();
        let theirs = receive(&mut alice, &mut bob).record;
        alice.call_ended(ours, outcome).unwrap();
        bob.call_ended(theirs, outcome).unwrap();
        assert_eq!(chat(&mut alice, &conversation).unread, 0);
        let chat = chat(&mut bob, &conversation);
        assert_eq!(chat.unread, unread, "{outcome:?}");
        bob.mark_read(chat.queue).unwrap();
    }
    assert_eq!(calls(&mut alice, &conversation).len(), 3);
}

#[test]
fn a_call_can_be_forgotten_or_lose_its_chat() {
    let (mut alice, mut bob) = (client(), client());
    let conversation = connect(&mut alice, &mut bob);
    let secret = CallSecret::new().unwrap();
    alice.send(&conversation, "ciao").unwrap();
    let first = alice.start_call(&conversation, &secret).unwrap();
    alice.forget_call(first).unwrap();
    assert!(calls(&mut alice, &conversation).is_empty());
    assert_eq!(alice.history(&conversation, 9).unwrap().len(), 1);

    let second = alice.start_call(&conversation, &secret).unwrap();
    let queue = chat(&mut alice, &conversation).queue;
    alice.delete_chat(queue).unwrap();
    assert_eq!(alice.call_ended(second, CallOutcome::Declined), Ok(()));
}

#[test]
fn nobody_can_call_a_chat_that_is_closed_or_not_open_yet() {
    let (mut alice, mut bob) = (client(), client());
    let invite = alice.invite(&relay("relay.example")).unwrap();
    let conversation = bob.accept(&invite, &relay("relay.example")).unwrap();
    let envelope = bob.next_to_send(&[]).unwrap().unwrap();
    let queue = envelope.to.queue();
    alice
        .receive(queue, envelope.id, &envelope.payload)
        .unwrap();
    let secret = CallSecret::new().unwrap();
    // She does not know where to write yet.
    let result = alice.call_relay(&conversation);
    assert_eq!(result, Err(Error::NotConnected));
    let result = alice.start_call(&conversation, &secret);
    assert_eq!(result, Err(Error::NotConnected));
    deliver(&mut bob, &mut alice);
    assert!(alice.call_relay(&conversation).is_ok());

    bob.start_call(&conversation, &secret).unwrap();
    alice.block(queue).unwrap();
    assert_eq!(alice.call_relay(&conversation), Err(Error::Closed));
    // On its way before she blocked him.
    assert!(deliver(&mut bob, &mut alice).is_empty());
    deliver(&mut alice, &mut bob);
    let result = bob.start_call(&conversation, &secret);
    assert_eq!(result, Err(Error::Closed));
    assert_eq!(calls(&mut bob, &conversation).len(), 1);
}

#[test]
fn companies_and_groups_have_no_calls() {
    let (mut shop, mut ann) = (client(), client());
    let conversation = connect(&mut ann, &mut shop);
    let secret = CallSecret::new().unwrap();
    become_company(&mut shop);
    // A company says so before its first message.
    ann.send(&conversation, "ciao").unwrap();
    deliver(&mut ann, &mut shop);
    shop.send(&conversation, "ciao").unwrap();
    deliver(&mut shop, &mut ann);
    for client in [&mut shop, &mut ann] {
        let result = client.call_relay(&conversation);
        assert_eq!(result, Err(Error::NoCalls));
        let result = client.start_call(&conversation, &secret);
        assert_eq!(result, Err(Error::NoCalls));
    }
    let mut alice = client();
    alice
        .create_group(&relay("relay.example"), "Gita", "Alice")
        .unwrap();
    let group = alice.chats().unwrap().remove(0).conversation.unwrap();
    assert_eq!(alice.call_relay(&group), Err(Error::NoCalls));
}
