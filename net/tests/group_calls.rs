//! Calls in groups of real clients through a real relay.

mod common;

use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use common::{User, connect, start_old_relay, start_relay};
use tacita_core::address::RelayAddress;
use tacita_core::call::RoomId;
use tacita_core::client::groups::GroupChange;
use tacita_core::client::{Chat, Client};
use tacita_core::content::{Content, PastGroupCall};
use tacita_core::device::ConversationId;
use tacita_core::group_call::Tag;
use tacita_net::call::{Ending, Phase};
use tacita_net::group_call::{Attendee, NoCamera};
use tacita_net::messenger::{CallStatus, Error, Update};
use tacita_net::relay;
use tacita_relay::tls::RelayKey;
use tokio::runtime::Runtime;

fn until(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !done() {
        assert!(Instant::now() < deadline, "still waiting: {what}");
        thread::sleep(Duration::from_millis(10));
    }
}

fn entry(user: &User) -> Option<Chat> {
    let mut chats = user.chats().into_iter();
    chats.find(|chat| chat.group.is_some())
}

fn members(user: &User) -> usize {
    let Some(chat) = entry(user) else { return 0 };
    let group = user
        .messenger
        .with_client(|client| client.group(chat.queue));
    group.map_or(0, |group| group.people.iter().filter(|p| p.member).count())
}

/// Alice, Bob and Carol, in the group that Alice has created.
fn three(relay: &RelayAddress) -> ([User; 3], ConversationId) {
    let users = [(); 3].map(|()| User::new());
    let [alice, bob, carol] = &users;
    let messenger = &alice.messenger;
    connect(relay, alice, bob);
    connect(relay, alice, carol);
    let queue = messenger.create_group(relay, "Gita", "Alice").unwrap();
    let id = entry(alice).unwrap().conversation.unwrap();
    for (chat, user) in [bob, carol].into_iter().enumerate() {
        let contact = alice.chats()[chat].conversation.clone().unwrap();
        messenger.invite_to_group(queue, &contact).unwrap();
        let can_join = |client: &mut Client| client.can_join(&id);
        until("the invite", || {
            user.messenger.with_client(can_join).unwrap()
        });
        user.messenger.join_group(&id, "x").unwrap();
    }
    for user in &users {
        until("everyone", || members(user) == 3);
    }
    (users, id)
}

fn start() -> (Runtime, [User; 3], ConversationId) {
    let (runtime, relay) = start_relay("127.0.0.1:0", &RelayKey::generate().unwrap());
    let (users, id) = three(&relay);
    (runtime, users, id)
}

fn wait_call(user: &User, pick: impl Fn(&CallStatus) -> bool) -> CallStatus {
    user.wait(|update| match update {
        Update::Call(status) if pick(&status) => Some(status),
        _ => None,
    })
}

fn wait_phase(user: &User, phase: Phase) -> CallStatus {
    wait_call(user, |status| status.state.phase == phase)
}

/// Waits until this many others are in the call.
fn wait_people(user: &User, others: usize) -> Vec<Tag> {
    let status = wait_call(user, |status| {
        let people = status.people.as_ref().unwrap();
        status.state.phase == Phase::Talking && people.len() == others
    });
    let people = status.people.unwrap().into_iter();
    people.map(|person| person.tag).collect()
}

fn records(user: &User, group: &ConversationId) -> Vec<PastGroupCall> {
    let history = |client: &mut Client| client.history(group, 100);
    let messages = user.messenger.with_client(history).unwrap().into_iter();
    let call = |content| match content {
        Content::GroupCallRecord(call) => Some(call),
        _ => None,
    };
    messages
        .filter_map(|message| call(message.content))
        .collect()
}

/// Whether this has been heard, among what was already received.
fn hears(user: &User, voice: &[u8]) -> bool {
    let mut updates = user.received().into_iter();
    updates.any(|update| matches!(update, Update::Voice(_, _, sound) if sound == voice))
}

/// Speaks until all the others hear it, and returns whom they heard.
fn check_voice(from: &User, to: &[&User], voice: &[u8]) -> Vec<u64> {
    let heard = AtomicBool::new(false);
    thread::scope(|scope| {
        let (messenger, done) = (&from.messenger, &heard);
        scope.spawn(move || {
            while !done.load(Ordering::Relaxed) {
                messenger.active_call().unwrap().speak(voice.to_vec());
                thread::sleep(Duration::from_millis(20));
            }
        });
        let hear = |to: &&User| {
            to.wait(|update| match update {
                Update::Voice(from, _, sound) => (sound == voice).then_some(from),
                _ => None,
            })
        };
        let from = to.iter().map(hear).collect();
        heard.store(true, Ordering::Relaxed);
        from
    })
}

/// Alice, Bob and Carol, talking. With how the others know each of them.
fn talk(users: &[User; 3], id: &ConversationId) -> [u64; 3] {
    let [alice, bob, carol] = users;
    alice.messenger.call_group(id).unwrap();
    for user in [bob, carol] {
        wait_phase(user, Phase::Ringing);
        user.messenger.answer();
    }
    let identities = [alice, bob, carol].map(|user| {
        let identity = user.messenger.with_client(Client::identity).unwrap();
        (user, identity)
    });
    let [alices, bobs, carols] = [alice, bob, carol].map(|user| {
        let status = wait_call(user, |status| {
            let people = status.people.as_ref().unwrap();
            status.state.phase == Phase::Talking && people.len() == 2
        });
        status.people.unwrap()
    });
    let find = |people: &[Attendee], who: usize| {
        let mut people = people.iter();
        let person = people.find(|person| person.who == identities[who].1);
        person.unwrap().tag.to_number()
    };
    let tags = [find(&bobs, 0), find(&alices, 1), find(&alices, 2)];
    assert_eq!(tags[0], find(&carols, 0));
    tags
}

/// One that stands alone, in the only part that is looked at before a decoder.
fn key_picture(length: usize) -> Vec<u8> {
    let mut picture = vec![0x10, 0, 0, 0x9d, 0x01, 0x2a, 0x80, 0x02, 0xe0, 0x01];
    picture.resize(length, 7);
    picture
}

/// Films until all the others have seen so many pictures in a row, whose first bytes say
/// which they are. Returns the sizes that were asked for.
fn check_pictures(from: &User, tag: u64, to: &[&User], count: u8) -> Vec<u16> {
    // Nothing is left of those before.
    thread::sleep(Duration::from_millis(100));
    to.iter().for_each(|user| drop(user.received()));
    let done = AtomicBool::new(false);
    thread::scope(|scope| {
        let (messenger, done) = (&from.messenger, &done);
        let camera = scope.spawn(move || {
            let (mut number, mut sides) = (0u8, Vec::new());
            while !done.load(Ordering::Relaxed) {
                thread::sleep(Duration::from_millis(10));
                let call = messenger.active_call().unwrap();
                let Some(order) = call.next_picture() else {
                    continue;
                };
                sides.push(order.side);
                number = number.wrapping_add(1);
                call.show(if order.key {
                    key_picture(5000)
                } else {
                    vec![1, number, 9]
                });
            }
            sides
        });
        for user in to {
            let (mut last, mut seen) = (None, 0);
            while seen < count {
                let data = user.wait(|update| match update {
                    Update::Picture(who, picture) if who == tag => Some(picture.data),
                    _ => None,
                });
                if let [1, number, 9] = data[..] {
                    let follows = last.is_none_or(|last: u8| last.wrapping_add(1) == number);
                    assert!(follows, "{last:?} {number}");
                    last = Some(number);
                    seen += 1;
                } else {
                    assert_eq!(data, key_picture(5000));
                    (last, seen) = (None, 0);
                }
            }
        }
        done.store(true, Ordering::Relaxed);
        camera.join().unwrap()
    })
}

fn filming(status: &CallStatus) -> Vec<u64> {
    let people = status.people.iter().flatten();
    let on = people.filter(|person| person.films);
    on.map(|person| person.tag.to_number()).collect()
}

#[test]
fn a_group_sees_whoever_films() {
    let (_runtime, users, id) = start();
    let [alice_is, bob_is, carol_is] = talk(&users, &id);
    let [alice, bob, carol] = &users;
    alice.messenger.film(true);
    for user in [bob, carol] {
        wait_call(user, |status| filming(status) == [alice_is]);
    }
    // Nobody looks yet: nothing leaves.
    thread::sleep(Duration::from_millis(500));
    let call = |user: &User| user.messenger.active_call().unwrap();
    assert_eq!(call(alice).next_picture(), None);
    for user in [bob, carol] {
        call(user).look(alice_is, true);
    }
    let sides = check_pictures(alice, alice_is, &[bob, carol], 30);
    assert!(sides.iter().all(|side| *side == 640));
    // The voice has its own way.
    check_voice(bob, &[alice, carol], b"ti vedo");

    // A decoder that is lost gets another that stands alone.
    call(bob).start_again(alice_is);
    check_pictures(alice, alice_is, &[bob], 5);

    // All three, seen by all.
    for user in [bob, carol] {
        user.messenger.film(true);
    }
    wait_call(alice, |status| filming(status).len() == 2);
    for (user, tags) in [(alice, [bob_is, carol_is]), (bob, [alice_is, carol_is])] {
        for tag in tags {
            call(user).look(tag, true);
        }
    }
    call(carol).look(bob_is, true);
    let sides = check_pictures(bob, bob_is, &[alice, carol], 20);
    assert_eq!(sides.last(), Some(&480), "each is smaller");
    check_pictures(carol, carol_is, &[alice, bob], 20);

    alice.messenger.film(false);
    let on = |status: &CallStatus| !filming(status).contains(&alice_is);
    wait_call(bob, on);
    until("closed", || call(alice).next_picture().is_none());
    bob.messenger.hang_up();
    wait_call(alice, |status| filming(status) == [carol_is]);
}

#[test]
fn a_camera_follows_the_group_and_the_relay() {
    let key = RelayKey::generate().unwrap();
    let (runtime, relay) = start_relay("127.0.0.1:0", &key);
    let (users, id) = three(&relay);
    let [alice_is, ..] = talk(&users, &id);
    let [alice, bob, carol] = &users;
    alice.messenger.film(true);
    for user in [bob, carol] {
        user.messenger.active_call().unwrap().look(alice_is, true);
    }
    check_pictures(alice, alice_is, &[bob, carol], 5);
    // The key changes for everyone, and Carol has none.
    let removed = carol.messenger.with_client(Client::identity).unwrap();
    let queue = entry(alice).unwrap().queue;
    let change = GroupChange::Remove(removed);
    alice.messenger.change_group(queue, &change).unwrap();
    wait_phase(carol, Phase::Ended(Ending::HungUp));
    wait_people(bob, 1);
    check_pictures(alice, alice_is, &[bob], 20);

    drop(runtime);
    wait_call(bob, |status| status.state.weak);
    let (_runtime, _) = start_relay(relay.host(), &key);
    wait_call(bob, |status| !status.state.weak);
    check_pictures(alice, alice_is, &[bob], 20);
}

#[test]
fn an_old_relay_has_no_cameras_for_groups() {
    let (_runtime, relay) = start_old_relay("/v/");
    let (users, id) = three(&relay);
    talk(&users, &id);
    let [alice, bob, _] = &users;
    alice.messenger.film(true);
    let status = wait_call(alice, |status| status.no_camera.is_some());
    assert_eq!(status.no_camera, Some(NoCamera::OldRelay));
    check_voice(alice, &[bob], b"solo voce");
    alice.messenger.film(false);
    wait_call(alice, |status| status.no_camera.is_none());
}

#[test]
fn a_group_talks_and_goes_on_without_who_started() {
    let (_runtime, [alice, bob, carol], id) = start();
    alice.messenger.call_group(&id).unwrap();
    assert!(
        wait_phase(&alice, Phase::Talking)
            .people
            .unwrap()
            .is_empty()
    );
    let ringing = wait_phase(&bob, Phase::Ringing);
    let caller = alice.messenger.with_client(Client::identity).unwrap();
    assert!(!ringing.outgoing && ringing.people.unwrap()[0].who == caller);
    wait_phase(&carol, Phase::Ringing);
    let again = alice.messenger.call_group(&id);
    assert!(matches!(again, Err(Error::InCall)));

    bob.messenger.answer();
    let alice_is = wait_people(&bob, 1)[0].to_number();
    wait_people(&alice, 1);
    assert_eq!(check_voice(&alice, &[&bob], b"ciao"), [alice_is]);
    // Whoever has not answered yet hears nothing, is not heard and is not seen.
    let ringing = carol.messenger.active_call().unwrap();
    for _ in 0..4 {
        ringing.speak(b"too early".to_vec());
    }
    assert!(!hears(&carol, b"ciao"));
    carol.messenger.answer();
    wait_people(&carol, 2);
    wait_people(&alice, 2);
    wait_people(&bob, 2);
    assert_eq!(
        check_voice(&alice, &[&bob, &carol], b"tutti"),
        [alice_is; 2]
    );
    let bob_is = check_voice(&bob, &[&alice, &carol], b"eccomi");
    assert!(bob_is[0] == bob_is[1] && bob_is[0] != alice_is);

    bob.messenger.mute(true);
    let muted = |status: &CallStatus| {
        let people = status.people.as_ref().unwrap();
        people
            .iter()
            .any(|it| it.muted && it.tag.to_number() == bob_is[0])
    };
    wait_call(&carol, muted);

    assert!(!hears(&bob, b"too early"));

    let left = Instant::now();
    alice.messenger.hang_up();
    let end = wait_phase(&alice, Phase::Ended(Ending::HungUp));
    assert!(end.state.talked > Duration::ZERO);
    wait_people(&bob, 1);
    wait_people(&carol, 1);
    assert!(left.elapsed() < Duration::from_secs(5), "she said goodbye");
    check_voice(&carol, &[&bob], b"e noi?");
    let call = records(&alice, &id)[0];
    assert!(call.talked > 0 && !call.over);

    // She comes back to the same one.
    alice.messenger.call_group(&id).unwrap();
    wait_people(&alice, 2);
    assert_eq!(records(&alice, &id).len(), 1);
    for user in [&alice, &bob, &carol] {
        user.messenger.hang_up();
        wait_phase(user, Phase::Ended(Ending::HungUp));
    }
    for user in [&alice, &bob, &carol] {
        user.messenger.check_group_calls(&id);
        until("the end", || records(user, &id)[0].over);
        assert_eq!(entry(user).unwrap().unread, 0);
        assert_eq!(records(user, &id).len(), 1);
    }
}

#[test]
fn the_pieces_of_a_voice_keep_their_order() {
    let (_runtime, [alice, bob, _], id) = start();
    alice.messenger.call_group(&id).unwrap();
    wait_phase(&bob, Phase::Ringing);
    bob.messenger.answer();
    wait_people(&bob, 1);
    let call = alice.messenger.active_call().unwrap();
    // A few at a time: what cannot leave at once is thrown away.
    for number in 0..20 {
        call.speak(vec![number; 80]);
        thread::sleep(Duration::from_millis(20));
    }
    for expected in 0..20 {
        let (number, sound) = bob.wait(|update| match update {
            Update::Voice(_, number, sound) => Some((number, sound)),
            _ => None,
        });
        assert_eq!((number, sound), (expected, vec![expected as u8; 80]));
    }
}

#[test]
fn whoever_does_not_answer_finds_the_call_in_the_chat() {
    let (_runtime, [alice, bob, carol], id) = start();
    alice.messenger.call_group(&id).unwrap();
    wait_phase(&bob, Phase::Ringing);
    wait_phase(&carol, Phase::Ringing);
    bob.messenger.hang_up();
    wait_phase(&bob, Phase::Ended(Ending::Declined));
    assert!(!records(&bob, &id)[0].over && entry(&bob).unwrap().unread == 1);
    // Later he changes his mind.
    bob.messenger.call_group(&id).unwrap();
    wait_people(&bob, 1);
    wait_people(&alice, 1);
    alice.messenger.hang_up();
    bob.messenger.hang_up();
    // Nobody is there any more, and she had never answered.
    wait_phase(&carol, Phase::Ended(Ending::Unanswered));
    carol.wait(|update| matches!(update, Update::MissedCall(_)).then_some(()));
    until("the end", || records(&carol, &id)[0].over);
    let call = records(&carol, &id)[0];
    assert!(call.talked == 0 && entry(&carol).unwrap().unread == 1);
}

#[test]
fn two_calls_that_start_together_become_one() {
    let (_runtime, [alice, bob, carol], id) = start();
    thread::scope(|scope| {
        for messenger in [&alice.messenger, &bob.messenger] {
            scope.spawn(|| {
                messenger.call_group(&id).unwrap();
                messenger.mute(true);
            });
        }
    });
    // Also what each had chosen follows them into the other call.
    for user in [&alice, &bob] {
        wait_call(user, |status| {
            let people = status.people.as_ref().unwrap();
            people.len() == 1 && people[0].muted
        });
    }
    check_voice(&alice, &[&bob], b"insieme");
    check_voice(&bob, &[&alice], b"davvero");
    for user in [&alice, &bob] {
        until("one call", || records(user, &id).len() == 1);
    }
    assert!(records(&alice, &id)[0].room == records(&bob, &id)[0].room);
    carol.messenger.answer();
}

#[test]
fn an_old_notice_does_not_ring() {
    let (_runtime, [alice, bob, _], id) = start();
    let room = RoomId::new().unwrap();
    let began = Instant::now();
    let tell = |client: &mut Client| client.start_group_call(&id, room);
    alice.messenger.with_client(tell).unwrap();
    alice.messenger.send(&id, "I was calling").unwrap();
    bob.wait(|update| match update {
        Update::Call(status) => panic!("{status:?}"),
        Update::MissedCall(_) => Some(()),
        _ => None,
    });
    until("the end", || records(&bob, &id)[0].over);
    let waited = began.elapsed();
    assert!(waited < Duration::from_secs(8), "the relay knows at once");
}

#[test]
fn a_call_goes_on_after_the_relay_has_started_again() {
    let key = RelayKey::generate().unwrap();
    let (runtime, relay) = start_relay("127.0.0.1:0", &key);
    let ([alice, bob, carol], id) = three(&relay);
    alice.messenger.call_group(&id).unwrap();
    for user in [&bob, &carol] {
        wait_phase(user, Phase::Ringing);
        user.messenger.answer();
    }
    wait_people(&bob, 2);
    wait_people(&carol, 2);
    // Without who has opened the room.
    alice.messenger.hang_up();
    wait_people(&bob, 1);
    wait_people(&carol, 1);
    drop(runtime);
    wait_call(&bob, |status| status.state.weak);
    let (_runtime, _) = start_relay(relay.host(), &key);
    wait_call(&bob, |status| !status.state.weak);
    check_voice(&bob, &[&carol], b"ci sei?");
    check_voice(&carol, &[&bob], b"eccomi");
}

#[test]
fn whoever_is_removed_is_out_of_the_call() {
    let (_runtime, [alice, bob, carol], id) = start();
    alice.messenger.call_group(&id).unwrap();
    for user in [&bob, &carol] {
        wait_phase(user, Phase::Ringing);
        user.messenger.answer();
    }
    for user in [&alice, &bob, &carol] {
        wait_people(user, 2);
    }
    let removed = carol.messenger.with_client(Client::identity).unwrap();
    let queue = entry(&alice).unwrap().queue;
    let change = GroupChange::Remove(removed);
    alice.messenger.change_group(queue, &change).unwrap();
    wait_phase(&carol, Phase::Ended(Ending::HungUp));
    wait_people(&alice, 1);
    wait_people(&bob, 1);
    check_voice(&alice, &[&bob], b"tra noi");
    assert!(carol.messenger.call_group(&id).is_err());

    // Without the group there is no call either.
    let queue = entry(&bob).unwrap().queue;
    bob.messenger.delete_chat(queue).unwrap();
    wait_phase(&bob, Phase::Ended(Ending::HungUp));
    wait_people(&alice, 0);
}

#[test]
fn a_group_calls_while_one_is_busy() {
    let (_runtime, [alice, bob, carol], id) = start();
    let chat = alice.chats()[0].conversation.clone().unwrap();
    alice.messenger.call(&chat, false).unwrap();
    wait_phase(&bob, Phase::Ringing);
    bob.messenger.answer();
    wait_phase(&alice, Phase::Talking);
    carol.messenger.call_group(&id).unwrap();
    for user in [&alice, &bob] {
        user.wait(|update| matches!(update, Update::MissedCall(_)).then_some(()));
        assert!(user.messenger.active_call().unwrap().pair().is_some());
    }
    assert!(!records(&bob, &id)[0].over);
    bob.messenger.hang_up();
    wait_phase(&bob, Phase::Ended(Ending::HungUp));
    bob.messenger.call_group(&id).unwrap();
    wait_people(&bob, 1);
}

#[test]
fn an_old_relay_has_no_calls_for_groups() {
    let (_runtime, relay) = start_old_relay("/g/");
    let ([alice, ..], id) = three(&relay);
    alice.messenger.call_group(&id).unwrap();
    let end = wait_phase(&alice, Phase::Ended(Ending::Failed));
    assert!(matches!(end.problem, Some(relay::Error::TooOld)));
    assert!(records(&alice, &id).is_empty());
}
