//! Calls between real clients through a real relay.

mod common;

use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use common::{User, connect, start_limited_relay, start_old_relay, start_relay, start_relay_with};
use tacita_core::call::CallSecret;
use tacita_core::client::{Client, Event};
use tacita_core::content::{CallOutcome, Content};
use tacita_net::call::{Ending, Phase, State};
use tacita_net::messenger::{CallStatus, Error, Update};
use tacita_net::relay;
use tacita_relay::limits::Limits;
use tacita_relay::store::Store;
use tacita_relay::tls::RelayKey;
use tokio::runtime::Runtime;

fn two_users() -> (Runtime, User, User) {
    let (runtime, relay) = start_relay("127.0.0.1:0", &RelayKey::generate().unwrap());
    let (alice, bob) = (User::new(), User::new());
    connect(&relay, &alice, &bob);
    (runtime, alice, bob)
}

/// Calls the person of the chat at this position in the list.
fn call(user: &User, chat: usize) -> Result<(), Error> {
    let conversation = user.chats()[chat].conversation.clone().unwrap();
    user.messenger.call(&conversation, false)
}

fn wait_phase(user: &User, phase: Phase) -> CallStatus {
    user.wait(|update| match update {
        Update::Call(status) if status.state.phase == phase => Some(status),
        _ => None,
    })
}

fn wait_end(user: &User) -> (Ending, CallStatus) {
    user.wait(|update| match update {
        Update::Call(status) => match status.state.phase {
            Phase::Ended(ending) => Some((ending, status)),
            _ => None,
        },
        _ => None,
    })
}

fn wait_missed(user: &User) {
    user.wait(|update| matches!(update, Update::MissedCall(_)).then_some(()));
}

/// Speaks until the other side hears it.
fn check_voice(from: &User, to: &User, voice: &[u8]) {
    let heard = AtomicBool::new(false);
    thread::scope(|scope| {
        let (messenger, heard) = (&from.messenger, &heard);
        scope.spawn(move || {
            while !heard.load(Ordering::Relaxed) {
                messenger.active_call().unwrap().speak(voice.to_vec());
                thread::sleep(Duration::from_millis(20));
            }
        });
        to.wait(|update| match update {
            Update::Voice(0, _, sound) => (sound == voice).then_some(()),
            _ => None,
        });
        heard.store(true, Ordering::Relaxed);
    });
}

/// Which calls are in the history of the chat at this position.
fn history(user: &User, chat: usize) -> Vec<(bool, CallOutcome)> {
    let conversation = user.chats()[chat].conversation.clone().unwrap();
    let history = |client: &mut Client| client.history(&conversation, 100);
    let messages = user.messenger.with_client(history).unwrap().into_iter();
    let calls = messages.filter_map(|message| match message.content {
        Content::CallRecord(outcome) => Some((message.outgoing, outcome)),
        _ => None,
    });
    calls.collect()
}

fn answered(call: &(bool, CallOutcome)) -> bool {
    matches!(call.1, CallOutcome::Answered(_))
}

#[test]
fn two_people_talk() {
    let (_runtime, alice, bob) = two_users();
    call(&alice, 0).unwrap();
    assert!(!wait_phase(&bob, Phase::Ringing).outgoing);
    assert!(wait_phase(&alice, Phase::Ringing).outgoing);
    // A missed call, until he answers. Before that nobody hears anything.
    assert_eq!(history(&bob, 0), [(false, CallOutcome::Unanswered)]);
    alice
        .messenger
        .active_call()
        .unwrap()
        .speak(b"too early".to_vec());
    bob.messenger.answer();
    wait_phase(&alice, Phase::Talking);
    wait_phase(&bob, Phase::Talking);
    check_voice(&alice, &bob, b"ciao");
    check_voice(&bob, &alice, b"eccomi");
    assert!(answered(&history(&bob, 0)[0]) && answered(&history(&alice, 0)[0]));

    alice.messenger.hang_up();
    for user in [&alice, &bob] {
        let (ending, status) = wait_end(user);
        assert_eq!(ending, Ending::HungUp);
        assert!(status.state.talked > Duration::ZERO && status.problem.is_none());
        assert!(answered(&history(user, 0)[0]));
        assert_eq!(user.chats()[0].unread, 0);
    }
    // And again, from the other side.
    call(&bob, 0).unwrap();
    wait_phase(&alice, Phase::Ringing);
    bob.messenger.hang_up();
    assert_eq!(wait_end(&alice).0, Ending::Unanswered);
    wait_missed(&alice);
    assert_eq!(wait_end(&bob).0, Ending::Unanswered);
    assert_eq!(history(&alice, 0)[1], (false, CallOutcome::Unanswered));
    assert_eq!(history(&bob, 0)[1], (true, CallOutcome::Unanswered));
    assert_eq!(alice.chats()[0].unread, 1);
}

/// A picture in VP8, as large as this, that stands alone.
fn key_picture(length: usize) -> Vec<u8> {
    let mut picture = vec![0x10, 0, 0, 0x9d, 0x01, 0x2a, 0x80, 0x02, 0xe0, 0x01];
    picture.resize(length, 9);
    picture
}

/// Sends pictures until the other side has seen some, and returns how many were asked to
/// stand alone.
fn check_pictures(from: &User, to: &User, length: usize) -> usize {
    let done = AtomicBool::new(false);
    thread::scope(|scope| {
        let (call, done) = (from.messenger.active_call().unwrap().pair().unwrap(), &done);
        let camera = scope.spawn(move || {
            let mut keys = 0;
            while !done.load(Ordering::Relaxed) {
                if let Some(order) = call.next_picture() {
                    keys += usize::from(order.key);
                    call.show(match order.key {
                        true => key_picture(length),
                        false => vec![1; length],
                    });
                }
                thread::sleep(Duration::from_millis(5));
            }
            keys
        });
        for count in 0..10 {
            let picture = to.wait(|update| match update {
                Update::Picture(_, picture) => Some(picture),
                _ => None,
            });
            assert_eq!(picture.data.len(), length);
            assert!(count > 0 || picture.size == Some((640, 480)));
        }
        done.store(true, Ordering::Relaxed);
        camera.join().unwrap()
    })
}

fn wait_state(user: &User, wanted: impl Fn(&State) -> bool) -> State {
    user.wait(|update| match update {
        Update::Call(status) => wanted(&status.state).then_some(status.state),
        _ => None,
    })
}

#[test]
fn two_people_see_each_other() {
    let (_runtime, alice, bob) = two_users();
    let conversation = alice.chats()[0].conversation.clone().unwrap();
    alice.messenger.call(&conversation, true).unwrap();
    // Bob knows before he answers.
    assert!(wait_phase(&bob, Phase::Ringing).state.films);
    let call = |user: &User| user.messenger.active_call().unwrap().pair().unwrap();
    assert_eq!(call(&alice).next_picture(), None, "nobody has answered");
    bob.messenger.answer();
    assert!(!wait_state(&alice, |state| state.sees).films);
    let state = wait_state(&bob, |state| state.sees);
    assert!(state.films && state.phase == Phase::Talking);
    assert_eq!(call(&alice).next_picture(), None, "nobody looks");
    call(&bob).look(true);
    assert_eq!(check_pictures(&alice, &bob, 5000), 1);
    check_voice(&alice, &bob, b"can you see me?");

    // The decoder of Bob did not understand.
    call(&bob).start_again();
    assert!(check_pictures(&alice, &bob, 300) >= 1);

    call(&bob).film(true);
    assert!(wait_state(&alice, |state| state.films).films);
    call(&alice).look(true);
    check_pictures(&bob, &alice, 3000);
    call(&alice).film(false);
    wait_state(&bob, |state| !state.films);
    // Bob may have known of a moment without pictures from before.
    alice.wait_until(|alice| call(alice).next_picture().is_none());
    let camera = call(&bob);
    bob.messenger.hang_up();
    assert_eq!(wait_end(&alice).0, Ending::HungUp);
    wait_end(&bob);
    thread::sleep(Duration::from_millis(200));
    assert_eq!(camera.next_picture(), None);
}

#[test]
fn pictures_are_as_good_as_the_relay_allows() {
    let limits = Limits {
        call_rate: 16 * 1024,
        ..Limits::default()
    };
    let key = RelayKey::generate().unwrap();
    let (_runtime, relay) = start_limited_relay("127.0.0.1:0", &key, Store::in_memory(), limits);
    let (alice, bob) = (User::new(), User::new());
    connect(&relay, &alice, &bob);
    let conversation = alice.chats()[0].conversation.clone().unwrap();
    alice.messenger.call(&conversation, true).unwrap();
    wait_phase(&bob, Phase::Ringing);
    bob.messenger.answer();
    wait_state(&bob, |state| state.sees);
    bob.messenger
        .active_call()
        .unwrap()
        .pair()
        .unwrap()
        .look(true);
    let camera = alice.messenger.active_call().unwrap().pair().unwrap();
    let order = loop {
        if let Some(order) = camera.next_picture() {
            break order;
        }
        thread::sleep(Duration::from_millis(5));
    };
    // The least, before knowing anything else about the network.
    assert_eq!(order.rate, 100_000);
}

#[test]
fn whoever_looks_again_starts_from_a_whole_picture() {
    let (_runtime, alice, bob) = two_users();
    let conversation = alice.chats()[0].conversation.clone().unwrap();
    alice.messenger.call(&conversation, true).unwrap();
    wait_phase(&bob, Phase::Ringing);
    bob.messenger.answer();
    let call = |user: &User| user.messenger.active_call().unwrap().pair().unwrap();
    wait_state(&bob, |state| state.sees);
    call(&bob).look(true);
    check_pictures(&alice, &bob, 3000);
    // They have a new decoder, and what follows was made for the old one.
    call(&bob).look(false);
    call(&bob).look(true);
    call(&alice).show(vec![1; 100]);
    call(&alice).show(key_picture(200));
    let length = bob.wait(|update| match update {
        // Some of the others may still be on their way to him.
        Update::Picture(_, picture) => Some(picture.data.len()).filter(|length| *length < 3000),
        _ => None,
    });
    assert_eq!(length, 200);
}

#[test]
fn a_call_can_be_declined() {
    let (_runtime, alice, bob) = two_users();
    call(&alice, 0).unwrap();
    wait_phase(&bob, Phase::Ringing);
    bob.messenger.hang_up();
    for (user, outgoing) in [(&alice, true), (&bob, false)] {
        assert_eq!(wait_end(user).0, Ending::Declined);
        assert_eq!(history(user, 0), [(outgoing, CallOutcome::Declined)]);
    }
}

#[test]
fn whoever_is_away_finds_a_missed_call() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("bob");
    let (_runtime, relay) = start_relay("127.0.0.1:0", &RelayKey::generate().unwrap());
    let (alice, bob) = (User::new(), User::open(&path));
    connect(&relay, &alice, &bob);
    drop(bob);
    call(&alice, 0).unwrap();
    while history(&alice, 0).is_empty() {
        thread::sleep(Duration::from_millis(10));
    }
    alice.wait_sent();
    alice.messenger.hang_up();
    assert_eq!(wait_end(&alice).0, Ending::Unanswered);

    let bob = User::open(&path);
    // It never rings.
    bob.wait(|update| match update {
        Update::MissedCall(_) => Some(()),
        Update::Call(status) => panic!("{status:?}"),
        _ => None,
    });
    assert_eq!(history(&bob, 0), [(false, CallOutcome::Unanswered)]);
    assert_eq!(bob.chats()[0].unread, 1);
}

#[test]
fn only_one_call_at_a_time() {
    let (_runtime, relay) = start_relay("127.0.0.1:0", &RelayKey::generate().unwrap());
    let (alice, bob, carol) = (User::new(), User::new(), User::new());
    connect(&relay, &alice, &bob);
    connect(&relay, &alice, &carol);
    call(&alice, 0).unwrap();
    assert!(matches!(call(&alice, 1), Err(Error::InCall)));
    wait_phase(&bob, Phase::Ringing);
    bob.messenger.answer();
    wait_phase(&alice, Phase::Talking);

    call(&carol, 0).unwrap();
    assert_eq!(wait_end(&carol).0, Ending::Busy);
    assert_eq!(history(&carol, 0), [(true, CallOutcome::Busy)]);
    wait_missed(&alice);
    assert_eq!(history(&alice, 1), [(false, CallOutcome::Unanswered)]);
    // The first call has not noticed.
    check_voice(&alice, &bob, b"still here");
    check_voice(&bob, &alice, b"me too");
}

#[test]
fn two_people_who_call_each_other_at_once_talk() {
    let (_runtime, alice, bob) = two_users();
    // Whose room is chosen depends on chance.
    for count in 1..=6 {
        // It returns before the other side can know.
        call(&alice, 0).unwrap();
        call(&bob, 0).unwrap();
        for user in [&alice, &bob] {
            user.wait(|update| match update {
                Update::MissedCall(_) => panic!("nobody missed anything"),
                Update::Call(status) => match status.state.phase {
                    Phase::Talking => Some(()),
                    Phase::Ringing if !status.outgoing => panic!("it must not ring"),
                    Phase::Ended(ending) => panic!("{ending:?}"),
                    _ => None,
                },
                _ => None,
            });
        }
        check_voice(&alice, &bob, b"you too?");
        alice.messenger.hang_up();
        for user in [&alice, &bob] {
            user.wait(|update| match update {
                // The notice that crossed ours can arrive as late as now.
                Update::MissedCall(_) => panic!("nobody missed anything"),
                Update::Call(status) => {
                    (status.state.phase == Phase::Ended(Ending::HungUp)).then_some(())
                }
                _ => None,
            });
        }
        // Each has one call for both, which only one of them made.
        let histories = || (history(&alice, 0), history(&bob, 0));
        let deadline = Instant::now() + Duration::from_secs(5);
        thread::sleep(Duration::from_millis(50));
        // A late notice is in the history until someone has looked in its room.
        while histories().0.len() + histories().1.len() > 2 * count && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(10));
        }
        let (ours, theirs) = histories();
        assert_eq!((ours.len(), theirs.len()), (count, count));
        assert!(ours.iter().chain(&theirs).all(answered));
        assert_ne!(ours[count - 1].0, theirs[count - 1].0);
    }
}

#[test]
fn a_notice_that_crossed_a_call_can_arrive_after_its_end() {
    let (_runtime, alice, bob) = two_users();
    call(&alice, 0).unwrap();
    wait_phase(&bob, Phase::Ringing);
    bob.messenger.answer();
    wait_phase(&alice, Phase::Talking);
    alice.messenger.hang_up();
    wait_end(&alice);
    // Among so many rooms the highest is above theirs, which is the one they chose.
    let secrets = (0..10_000).map(|_| CallSecret::new().unwrap());
    let secret = secrets.max_by_key(CallSecret::room).unwrap();
    let conversation = bob.chats()[0].conversation.clone().unwrap();
    let start = |client: &mut Client| client.start_call(&conversation, &secret);
    bob.messenger.with_client(start).unwrap();
    bob.send(0, "hello");
    let text = alice.wait(|update| match update {
        Update::MissedCall(_) => panic!("nobody missed anything"),
        Update::Received(Event::Message(_, Content::Text(text))) => Some(text),
        _ => None,
    });
    assert_eq!(text, "hello");
    // Until it has looked in the room, the call is in the history.
    let deadline = Instant::now() + Duration::from_secs(5);
    while history(&alice, 0).len() > 1 {
        assert!(Instant::now() < deadline);
        thread::sleep(Duration::from_millis(10));
    }
    assert!(answered(&history(&alice, 0)[0]));
}

#[test]
fn a_call_survives_a_break_of_the_network() {
    let key = RelayKey::generate().unwrap();
    let (runtime, relay) = start_relay("127.0.0.1:0", &key);
    let (alice, bob) = (User::new(), User::new());
    connect(&relay, &alice, &bob);
    call(&alice, 0).unwrap();
    wait_phase(&bob, Phase::Ringing);
    bob.messenger.answer();
    check_voice(&bob, &alice, b"before");
    drop(runtime);
    let weak = |update| match update {
        Update::Call(status) => (status.state.weak).then_some(status.state.phase),
        _ => None,
    };
    assert_eq!(alice.wait(weak), Phase::Talking);
    // Nobody can hear this now: he will say it again.
    bob.messenger
        .active_call()
        .unwrap()
        .pair()
        .unwrap()
        .film(true);
    let (_runtime, _) = start_relay_with(relay.host(), &key, Store::in_memory());
    check_voice(&alice, &bob, b"after");
    check_voice(&bob, &alice, b"after");
    wait_state(&alice, |state| state.films);
    bob.messenger.hang_up();
    assert_eq!(wait_end(&alice).0, Ending::HungUp);
}

#[test]
fn a_call_that_cannot_start_says_why() {
    let problem = |user: &User| {
        call(user, 0).unwrap();
        let (ending, status) = wait_end(user);
        assert_eq!(ending, Ending::Failed);
        // Nobody was told, and there is nothing to remember.
        assert!(history(user, 0).is_empty());
        status.problem.unwrap()
    };
    let (runtime, relay) = start_old_relay("/c/");
    let (alice, bob) = (User::new(), User::new());
    connect(&relay, &alice, &bob);
    assert!(matches!(problem(&alice), relay::Error::TooOld));
    drop(runtime);
    assert!(matches!(problem(&alice), relay::Error::Unreachable(_)));

    let limits = Limits {
        calls: 0,
        ..Limits::default()
    };
    let key = RelayKey::generate().unwrap();
    let (_runtime, relay) = start_limited_relay("127.0.0.1:0", &key, Store::in_memory(), limits);
    let (alice, bob) = (User::new(), User::new());
    connect(&relay, &alice, &bob);
    assert!(matches!(problem(&alice), relay::Error::TooMuch));
}

#[test]
fn a_blocked_person_cannot_call() {
    let (_runtime, alice, bob) = two_users();
    let queue = alice.chats()[0].queue;
    alice.messenger.block(queue).unwrap();
    let error = call(&alice, 0).err().unwrap();
    assert!(matches!(error, Error::Core(tacita_core::Error::Closed)));
    drop(bob);
}

#[test]
fn false_calls_keep_only_a_few_threads_busy() {
    // A relay that lets nobody into a room: whoever is called insists for a while.
    let limits = Limits {
        calls: 0,
        ..Limits::default()
    };
    let key = RelayKey::generate().unwrap();
    let (_runtime, relay) = start_limited_relay("127.0.0.1:0", &key, Store::in_memory(), limits);
    let (alice, bob) = (User::new(), User::new());
    connect(&relay, &alice, &bob);
    let conversation = alice.chats()[0].conversation.clone().unwrap();
    for _ in 0..20 {
        let secret = CallSecret::new().unwrap();
        let start = |client: &mut Client| client.start_call(&conversation, &secret);
        alice.messenger.with_client(start).unwrap();
    }
    alice.messenger.send(&conversation, "hello").unwrap();
    // It has room for 16, and does not even look for the others.
    let start = Instant::now();
    for _ in 0..4 {
        wait_missed(&bob);
    }
    assert!(start.elapsed() < Duration::from_secs(5));
    wait_missed(&bob);
    assert!(start.elapsed() > Duration::from_secs(5));
    // They are all in the history.
    assert_eq!(history(&bob, 0).len(), 20);
}
