//! One person with several devices, through a real relay. See ADR 0039.

mod common;

use std::thread;
use std::time::{Duration, Instant};

use common::{User, connect, link, start_relay};
use tacita_core::client::{Client, Event};
use tacita_core::content::{CallOutcome, Content};
use tacita_net::call::{Ending, Phase};
use tacita_net::messenger::{AnyCall, Update};
use tacita_relay::tls::RelayKey;
use tokio::runtime::Runtime;

/// Alice with a phone and a computer, and Bob, who knows that she has both.
fn alice_has_two() -> (Runtime, User, User, User) {
    let (runtime, relay) = start_relay("127.0.0.1:0", &RelayKey::generate().unwrap());
    let (phone, bob) = (User::new(), User::new());
    connect(&relay, &phone, &bob);
    phone.send(0, "before");
    assert_eq!(bob.wait_text(), "before");
    let pc = link(&relay, &phone);
    // Until both write to all the devices.
    for user in [&phone, &pc, &bob] {
        user.wait_until(|user| readers(user) == 3);
    }
    pc.wait_until(|pc| texts(pc) == ["before"]);
    (runtime, phone, pc, bob)
}

fn readers(user: &User) -> usize {
    let chat = user.chats().into_iter().next();
    let Some(id) = chat.and_then(|chat| chat.conversation) else {
        return 0;
    };
    let readers = |client: &mut Client| client.readers(&id);
    user.messenger.with_client(readers).unwrap().len()
}

fn texts(user: &User) -> Vec<String> {
    let id = user.chats()[0].conversation.clone().unwrap();
    let history = |client: &mut Client| client.history(&id, 100);
    let messages = user.messenger.with_client(history).unwrap().into_iter();
    let texts = messages.filter_map(|message| match message.content {
        Content::Text(text) => Some(text),
        _ => None,
    });
    texts.collect()
}

fn calls(user: &User) -> Vec<CallOutcome> {
    let id = user.chats()[0].conversation.clone().unwrap();
    let history = |client: &mut Client| client.history(&id, 100);
    let messages = user.messenger.with_client(history).unwrap().into_iter();
    let calls = messages.filter_map(|message| match message.content {
        Content::CallRecord(outcome) => Some(outcome),
        _ => None,
    });
    calls.collect()
}

fn wait_phase(user: &User, phase: Phase) {
    user.wait(|update| match update {
        Update::Call(status) => (status.state.phase == phase).then_some(()),
        Update::MissedCall(_) => panic!("missed"),
        _ => None,
    });
}

fn call(user: &User) {
    let id = user.chats()[0].conversation.clone().unwrap();
    user.messenger.call(&id, false).unwrap();
}

/// Speaks until the other side hears it.
fn check_voice(from: &AnyCall, to: &User, voice: &[u8]) {
    let heard = || {
        let arrived = to.received();
        let is = |update: &Update| matches!(update, Update::Voice(_, _, it) if it == voice);
        arrived.iter().any(is)
    };
    let deadline = Instant::now() + Duration::from_secs(20);
    while !heard() {
        assert!(Instant::now() < deadline);
        from.speak(voice.to_vec());
        thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn everything_said_is_on_all_the_devices() {
    let (_runtime, phone, pc, bob) = alice_has_two();
    pc.send(0, "from the pc");
    assert_eq!(bob.wait_text(), "from the pc");
    phone.wait_until(|phone| texts(phone).len() == 2);
    bob.send(0, "hello");
    assert_eq!(phone.wait_text(), "hello");
    assert_eq!(pc.wait_text(), "hello");
    for user in [&phone, &pc, &bob] {
        assert_eq!(texts(user), ["before", "from the pc", "hello"]);
    }
    // Read on one, read on the other.
    let queue = pc.chats()[0].queue;
    pc.messenger.change(|pc| pc.mark_read(queue)).unwrap();
    phone.wait_until(|phone| phone.chats()[0].unread == 0);
}

#[test]
fn a_call_rings_on_all_the_devices_and_one_answers() {
    let (_runtime, phone, pc, bob) = alice_has_two();
    call(&bob);
    for user in [&bob, &phone, &pc] {
        wait_phase(user, Phase::Ringing);
    }
    pc.messenger.answer();
    wait_phase(&bob, Phase::Talking);
    wait_phase(&phone, Phase::Ended(Ending::Elsewhere));
    let on = |user: &User| user.messenger.active_call().unwrap();
    check_voice(&on(&pc), &bob, b"eccomi");
    bob.messenger.hang_up();
    wait_phase(&pc, Phase::Ended(Ending::HungUp));
    let answered = |user: &User| matches!(calls(user)[..], [CallOutcome::Answered(_)]);
    for user in [&phone, &pc, &bob] {
        user.wait_until(answered);
    }
    let missed = |update: &Update| matches!(update, Update::MissedCall(_));
    assert!(!phone.received().iter().any(missed));

    // Declined on one, declined on all.
    call(&bob);
    for user in [&phone, &pc] {
        wait_phase(user, Phase::Ringing);
    }
    phone.messenger.hang_up();
    wait_phase(&pc, Phase::Ended(Ending::Elsewhere));
    wait_phase(&bob, Phase::Ended(Ending::Declined));
    pc.wait_until(|pc| calls(pc).last() == Some(&CallOutcome::Declined));
}

#[test]
fn a_removed_device_finds_out() {
    let (_runtime, phone, pc, bob) = alice_has_two();
    let id = pc.messenger.with_client(Client::identity).unwrap();
    phone.messenger.unlink(&id).unwrap();
    pc.wait(|update| matches!(update, Update::Received(Event::Unlinked)).then_some(()));
    assert!(pc.messenger.with_client(Client::is_unlinked).unwrap());
    bob.wait_until(|bob| readers(bob) == 2);
    bob.send(0, "secret");
    assert_eq!(phone.wait_text(), "secret");
    assert!(!texts(&pc).contains(&"secret".into()));
}

#[test]
fn two_calls_that_cross_become_one_on_all_the_devices() {
    let (_runtime, phone, pc, bob) = alice_has_two();
    let id = phone.chats()[0].conversation.clone().unwrap();
    // Neither waits for the notice of the other.
    call(&bob);
    phone.messenger.call(&id, false).unwrap();
    wait_phase(&phone, Phase::Talking);
    wait_phase(&bob, Phase::Talking);
    bob.messenger.hang_up();
    for user in [&phone, &pc, &bob] {
        user.wait_until(|user| matches!(calls(user)[..], [CallOutcome::Answered(_)]));
    }
}
