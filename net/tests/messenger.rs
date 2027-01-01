//! Real clients talking through a real relay.

mod common;

use std::io::{Read as _, Write as _};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::num::NonZeroU32;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use common::{User, connect, start_limited_relay, start_relay, start_relay_with};
use tacita_core::address::RelayAddress;
use tacita_core::client::{Client, Event};
use tacita_core::content::{Content, Note};
use tacita_net::messenger::{Error, Update};
use tacita_net::relay;
use tacita_relay::limits::{Budget, Limits};
use tacita_relay::store::Store;
use tacita_relay::tls::RelayKey;

#[test]
fn two_users_exchange_messages() {
    let (_runtime, relay) = start_relay("127.0.0.1:0", &RelayKey::generate().unwrap());
    let (alice, bob) = (User::new(), User::new());
    connect(&relay, &alice, &bob);
    bob.send(0, "ciao");
    assert_eq!(alice.wait_text(), "ciao");
    alice.send(0, "eccomi");
    assert_eq!(bob.wait_text(), "eccomi");
    alice.wait_sent();
    assert!(!alice.chats()[0].last.as_ref().unwrap().waiting);
}

#[test]
fn both_names_arrive_on_their_own() {
    let (_runtime, relay) = start_relay("127.0.0.1:0", &RelayKey::generate().unwrap());
    let (alice, bob) = (User::new(), User::new());
    let invite = alice.messenger.invite(&relay).unwrap();
    let queue = invite.destination.address().queue();
    alice.messenger.introduce(queue, "Alice").unwrap();
    let queue = bob.messenger.accept(&invite, &relay).unwrap();
    bob.messenger.introduce(queue, "Bob").unwrap();
    for (user, expected) in [(&alice, "Bob"), (&bob, "Alice")] {
        user.wait(|update| matches!(update, Update::Received(Event::Named(_))).then_some(()));
        assert_eq!(user.chats()[0].peer_name, expected);
    }
}

#[test]
fn messages_disappear_by_themselves() {
    let (_runtime, relay) = start_relay("127.0.0.1:0", &RelayKey::generate().unwrap());
    let (alice, bob) = (User::new(), User::new());
    connect(&relay, &alice, &bob);
    let queue = alice.chats()[0].queue;
    let second = NonZeroU32::new(1);
    alice
        .messenger
        .change(|alice| alice.set_lasting(queue, second))
        .unwrap();
    alice.send(0, "ciao");
    assert_eq!(bob.wait_text(), "ciao");
    let queue = bob.chats()[0].queue;
    bob.messenger.change(|bob| bob.mark_read(queue)).unwrap();
    for user in [&alice, &bob] {
        user.wait_until(|user| {
            let last = user.chats()[0]
                .last
                .as_ref()
                .map(|last| last.content.clone());
            matches!(last, Some(Content::Note(Note::Lasting(1))))
        });
    }
}

#[test]
fn each_chat_stays_separate() {
    let (_runtime, relay) = start_relay("127.0.0.1:0", &RelayKey::generate().unwrap());
    let (alice, bob, carol) = (User::new(), User::new(), User::new());
    connect(&relay, &alice, &bob);
    connect(&relay, &alice, &carol);
    alice.send(0, "per bob");
    alice.send(1, "per carol");
    assert_eq!(bob.wait_text(), "per bob");
    assert_eq!(carol.wait_text(), "per carol");
}

#[test]
fn everything_continues_after_all_programs_restart() {
    let folder = tempfile::tempdir().unwrap();
    let path = |name| folder.path().join(name);
    let key = RelayKey::generate().unwrap();
    let store = || Store::open(&path("relay")).unwrap();
    let (runtime, relay) = start_relay_with("127.0.0.1:0", &key, store());

    // Alice closes the app right after creating the invite.
    let alice = User::open(&path("alice"));
    let invite = alice.messenger.invite(&relay).unwrap();
    drop(alice);
    let bob = User::open(&path("bob"));
    bob.messenger.accept(&invite, &relay).unwrap();
    bob.send(0, "one");
    // Alice's queue may not exist yet, if she closed the app so early.
    let alice = User::open(&path("alice"));
    assert_eq!(alice.wait_text(), "one");
    drop(alice);

    // Alice is away. The message reaches the relay, which then restarts.
    bob.send(0, "two");
    bob.wait_sent();
    drop(runtime);
    // Bob writes with the relay down, and closes the app.
    bob.wait(|update| matches!(update, Update::Offline(_)).then_some(()));
    bob.send(0, "three");
    assert!(bob.chats()[0].last.as_ref().unwrap().waiting);
    drop(bob);

    let (_runtime, _) = start_relay_with(relay.host(), &key, store());
    let alice = User::open(&path("alice"));
    assert_eq!(alice.wait_text(), "two");
    let bob = User::open(&path("bob"));
    assert_eq!(alice.wait_text(), "three");
    bob.wait_sent();
}

#[test]
fn reconnects_by_itself_even_if_the_relay_lost_everything() {
    let key = RelayKey::generate().unwrap();
    let (runtime, relay) = start_relay("127.0.0.1:0", &key);
    let (alice, bob) = (User::new(), User::new());
    connect(&relay, &alice, &bob);
    drop(runtime);
    for user in [&alice, &bob] {
        user.wait(|update| matches!(update, Update::Offline(_)).then_some(()));
    }
    bob.send(0, "ciao");
    let (_runtime, _) = start_relay(relay.host(), &key);
    alice.wait(|update| matches!(update, Update::Online).then_some(()));
    assert_eq!(alice.wait_text(), "ciao");
}

#[test]
fn an_unreachable_relay_leaves_nothing_behind() {
    // Port 1 is reserved and nothing listens on it.
    let nobody = RelayAddress::new([1; 32], "127.0.0.1:1").unwrap();
    let user = User::new();
    let error = user.messenger.invite(&nobody).err().unwrap();
    assert!(matches!(error, Error::Relay(relay::Error::Unreachable(_))));
    assert!(user.chats().is_empty());
}

#[test]
fn an_invite_to_another_relay_is_refused() {
    let key = RelayKey::generate().unwrap();
    let (_runtime, relay) = start_relay("127.0.0.1:0", &key);
    let (_other, elsewhere) = start_relay("127.0.0.1:0", &key);
    let invite = User::new().messenger.invite(&relay).unwrap();
    let guest = User::new();
    let error = guest.messenger.accept(&invite, &elsewhere).err().unwrap();
    assert!(matches!(error, Error::Core(tacita_core::Error::OtherRelay)));
    assert!(guest.chats().is_empty());
}

#[test]
fn closing_releases_the_database_at_once() {
    let (_runtime, relay) = start_relay("127.0.0.1:0", &RelayKey::generate().unwrap());
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("alice");
    let alice = User::open(&path);
    alice.messenger.invite(&relay).unwrap();
    // A thread is now waiting up to 20 seconds for the relay.
    drop(alice);
    let alice = User::open(&path);
    assert_eq!(alice.chats().len(), 1);
    alice.messenger.refresh().unwrap();
    assert_eq!(alice.messenger.with_client(Client::unsent).unwrap(), 0);
}

/// Passes connections on to `target` until told to forget them, as a mobile network
/// does: they stay open, but nothing arrives any more.
fn start_forgetful_network(target: SocketAddr) -> (String, Arc<AtomicUsize>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let host = listener.local_addr().unwrap().to_string();
    let forgotten = Arc::new(AtomicUsize::new(0));
    let current = forgotten.clone();
    thread::spawn(move || {
        for client in listener.incoming() {
            let client = client.unwrap();
            let server = TcpStream::connect(target).unwrap();
            let born = current.load(Ordering::SeqCst);
            for (from, to) in [(&client, &server), (&server, &client)] {
                let (mut from, mut to) = (from.try_clone().unwrap(), to.try_clone().unwrap());
                let current = current.clone();
                thread::spawn(move || {
                    let mut bytes = [0; 4096];
                    while let Ok(length @ 1..) = from.read(&mut bytes) {
                        if born == current.load(Ordering::SeqCst) {
                            to.write_all(&bytes[..length]).unwrap_or_default();
                        }
                    }
                    let _ = to.shutdown(Shutdown::Both);
                });
            }
        }
    });
    (host, forgotten)
}

#[test]
fn returning_from_the_background_replaces_dead_connections() {
    let folder = tempfile::tempdir().unwrap();
    let key = RelayKey::generate().unwrap();
    let (_runtime, relay) = start_relay("127.0.0.1:0", &key);
    let (host, forgotten) = start_forgetful_network(relay.host().parse().unwrap());
    let relay = RelayAddress::new(key.public(), &host).unwrap();
    let (alice, bob) = (User::new(), User::open(&folder.path().join("bob")));
    connect(&relay, &alice, &bob);

    // Messages arrive in the background too.
    alice.messenger.set_idle(true).unwrap();
    bob.send(0, "one");
    assert_eq!(alice.wait_text(), "one");
    bob.wait_sent();
    drop(bob);

    // Until the network cuts the connection without telling.
    thread::sleep(Duration::from_millis(300));
    forgotten.fetch_add(1, Ordering::SeqCst);
    let bob = User::open(&folder.path().join("bob"));
    bob.send(0, "two");
    bob.wait_sent();
    alice.messenger.refresh().unwrap();
    assert_eq!(alice.wait_text(), "two");

    alice.messenger.set_idle(false).unwrap();
    bob.send(0, "three");
    assert_eq!(alice.wait_text(), "three");
}

#[test]
fn a_chat_deleted_offline_disappears_everywhere_later() {
    let folder = tempfile::tempdir().unwrap();
    let key = RelayKey::generate().unwrap();
    let store = || Store::open(&folder.path().join("relay")).unwrap();
    let (runtime, relay) = start_relay_with("127.0.0.1:0", &key, store());
    let (alice, bob, carol) = (
        User::open(&folder.path().join("alice")),
        User::new(),
        User::new(),
    );
    connect(&relay, &alice, &bob);
    connect(&relay, &alice, &carol);
    let mailboxes = alice.messenger.with_client(Client::mailboxes).unwrap();
    let (queue, read_key) = (mailboxes[0].address().queue(), mailboxes[0].read_key());

    drop(runtime);
    alice.messenger.delete_chat(queue).unwrap();
    assert_eq!(alice.chats().len(), 1);
    // The app closes before the relay is back.
    drop(alice);
    let (_runtime, relay) = start_relay_with(relay.host(), &key, store());
    let alice = User::open(&folder.path().join("alice"));

    bob.wait(|update| matches!(update, Update::Received(Event::Closed(_))).then_some(()));
    assert!(bob.chats()[0].closed);
    while !alice
        .messenger
        .with_client(Client::queues_to_delete)
        .unwrap()
        .is_empty()
    {
        thread::sleep(Duration::from_millis(20));
    }
    // Long enough for a leftover thread to create the queue again.
    thread::sleep(Duration::from_millis(1500));
    let connection = relay::Connection::new(&relay);
    let answer = connection.fetch(queue, read_key, Duration::ZERO);
    assert!(matches!(answer, Err(relay::Error::NoQueue)));

    // The other chat goes on.
    carol.send(0, "ciao");
    assert_eq!(alice.wait_text(), "ciao");
}

#[test]
fn deleting_while_connected_ends_the_wait_at_once() {
    let (_runtime, relay) = start_relay("127.0.0.1:0", &RelayKey::generate().unwrap());
    let (alice, bob) = (User::new(), User::new());
    connect(&relay, &alice, &bob);
    let mailbox = alice.messenger.with_client(Client::mailboxes).unwrap();
    let (queue, key) = (mailbox[0].address().queue(), mailbox[0].read_key());
    alice.messenger.delete_chat(queue).unwrap();
    bob.wait(|update| matches!(update, Update::Received(Event::Closed(_))).then_some(()));
    // The receiving thread was told that the queue is gone. It must not bring it back.
    thread::sleep(Duration::from_millis(1500));
    let answer = relay::Connection::new(&relay).fetch(queue, key, Duration::ZERO);
    assert!(matches!(answer, Err(relay::Error::NoQueue)));

    // Bob deletes his side too, and has nothing left to send.
    let queue = bob.chats()[0].queue;
    bob.messenger.delete_chat(queue).unwrap();
    assert!(bob.chats().is_empty() && bob.unsent() == 0);
}

#[test]
fn what_is_written_before_they_join_arrives_by_itself() {
    let (_runtime, relay) = start_relay("127.0.0.1:0", &RelayKey::generate().unwrap());
    let (alice, bob) = (User::new(), User::new());
    let invite = alice.messenger.invite(&relay).unwrap();
    let queue = alice.chats()[0].queue;
    alice.messenger.write(queue, "one").unwrap();
    alice.messenger.write(queue, "two").unwrap();
    bob.messenger.accept(&invite, &relay).unwrap();
    assert_eq!(bob.wait_text(), "one");
    assert_eq!(bob.wait_text(), "two");
    // The same call goes on working in the chat.
    alice.messenger.write(queue, "three").unwrap();
    assert_eq!(bob.wait_text(), "three");
}

/// Waits for a request and returns its number.
fn wait_request(user: &User) -> i64 {
    user.wait(|update| matches!(update, Update::Received(Event::Request)).then_some(()));
    let strangers = user.messenger.with_client(Client::strangers).unwrap();
    strangers.last().unwrap().number
}

#[test]
fn a_public_id_is_enough_to_write() {
    let (_runtime, relay) = start_relay("127.0.0.1:0", &RelayKey::generate().unwrap());
    let (alice, bob, carla) = (User::new(), User::new(), User::new());
    let id = alice.messenger.publish(&relay).unwrap();
    let ask = |user: &User, name: &str, text: &str| {
        user.messenger.request(&id, &relay, name, text).unwrap()
    };
    let queue = ask(&bob, "Bob", "hello");
    bob.messenger.write(queue, "are you there?").unwrap();
    let from_bob = wait_request(&alice);
    ask(&carla, "Carla", "hi");
    let from_carla = wait_request(&alice);
    assert!(alice.chats().is_empty());

    // The answer goes to the right one.
    let chat = alice.messenger.accept_stranger(from_bob).unwrap();
    bob.wait_connected();
    assert_eq!(alice.wait_text(), "are you there?");
    alice.messenger.write(chat, "yes").unwrap();
    assert_eq!(bob.wait_text(), "yes");
    assert!(!carla.chats()[0].connected);
    alice.messenger.accept_stranger(from_carla).unwrap();
    carla.wait_connected();
}

#[test]
fn a_replaced_public_id_disappears_from_the_relay() {
    let (_runtime, relay) = start_relay("127.0.0.1:0", &RelayKey::generate().unwrap());
    let (alice, bob) = (User::new(), User::new());
    let gone = || {
        let deadline = Instant::now() + Duration::from_secs(10);
        let left = || alice.messenger.with_client(Client::queues_to_delete);
        while !left().unwrap().is_empty() {
            assert!(Instant::now() < deadline, "the old queue is still there");
            thread::sleep(Duration::from_millis(20));
        }
    };
    alice.messenger.publish(&relay).unwrap();
    let id = alice.messenger.publish(&relay).unwrap();
    gone();
    let ask = |user: &User| user.messenger.request(&id, &relay, "", "hello");
    ask(&bob).unwrap();
    let number = wait_request(&alice);
    alice.messenger.unpublish().unwrap();
    gone();
    // Who had already written can still be answered.
    alice.messenger.accept_stranger(number).unwrap();
    bob.wait_connected();
}

#[test]
fn without_a_relay_nothing_is_published_or_asked() {
    let user = User::new();
    let nowhere = RelayAddress::new(RelayKey::generate().unwrap().public(), "127.0.0.1:1");
    let nowhere = nowhere.unwrap();
    assert!(matches!(
        user.messenger.publish(&nowhere),
        Err(Error::Relay(_))
    ));
    assert_eq!(user.messenger.with_client(Client::public_id).unwrap(), None);
    let mut other = Client::open(tacita_core::store::Store::in_memory().unwrap()).unwrap();
    let id = other.publish(&nowhere).unwrap();
    let asked = user.messenger.request(&id, &nowhere, "", "hello");
    assert!(matches!(asked, Err(Error::Relay(_))));
    assert!(user.chats().is_empty());
}

#[test]
fn nobody_insists_once_both_sides_are_gone() {
    let (_runtime, relay) = start_relay("127.0.0.1:0", &RelayKey::generate().unwrap());
    let (alice, bob) = (User::new(), User::new());
    let invite = alice.messenger.invite(&relay).unwrap();
    let queue = alice.chats()[0].queue;
    alice.messenger.delete_chat(queue).unwrap();
    let gone = || {
        let left = alice.messenger.with_client(Client::queues_to_delete);
        left.unwrap().is_empty()
    };
    while !gone() {
        thread::sleep(Duration::from_millis(20));
    }

    // Bob does not know, and his welcome waits in case the queue appears.
    bob.messenger.accept(&invite, &relay).unwrap();
    thread::sleep(Duration::from_millis(300));
    assert_eq!(bob.unsent(), 2);
    bob.messenger.delete_chat(bob.chats()[0].queue).unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    while bob.unsent() > 0 {
        assert!(Instant::now() < deadline, "still trying");
        thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn messages_beyond_the_limits_leave_later() {
    let limits = Limits {
        bytes: Budget {
            amount: 20_000,
            refill: Duration::from_secs(4),
        },
        ..Limits::default()
    };
    let key = RelayKey::generate().unwrap();
    let (_runtime, relay) = start_limited_relay("127.0.0.1:0", &key, Store::in_memory(), limits);
    let (alice, bob) = (User::new(), User::new());
    connect(&relay, &alice, &bob);

    let start = Instant::now();
    for number in 0..30 {
        alice.send(0, &number.to_string());
    }
    while alice.unsent() > 0 {
        alice.wait(|update| match update {
            // The relay is there, and people should not go looking for a network.
            Update::Offline(error) => panic!("{error}"),
            update => matches!(update, Update::Sent).then_some(()),
        });
    }
    for number in 0..30 {
        assert_eq!(bob.wait_text(), number.to_string());
    }
    assert!(
        start.elapsed() > Duration::from_secs(1),
        "nothing was refused"
    );
}

/// Waits until the last message of the first chat has arrived on the other device.
#[track_caller]
fn wait_arrived(user: &User) {
    user.wait_until(|user| {
        let last = user.chats().swap_remove(0).last;
        last.is_some_and(|message| message.arrived == Some(true))
    });
}

#[test]
fn receipts_and_answers_leave_by_themselves() {
    let (_runtime, relay) = start_relay("127.0.0.1:0", &RelayKey::generate().unwrap());
    let (alice, bob) = (User::new(), User::new());
    connect(&relay, &alice, &bob);
    bob.send(0, "vieni?");
    alice.wait_text();
    wait_arrived(&bob);
    let question = alice.chats()[0].last.clone().unwrap();
    let conversation = alice.chats()[0].conversation.clone().unwrap();
    let messenger = &alice.messenger;
    messenger
        .reply(&conversation, question.number, "sì")
        .unwrap();
    wait_arrived(&alice);
    let answer = bob.chats()[0].last.clone().unwrap().content;
    assert!(*answer.body() == Content::Text("sì".into()));
}

#[test]
fn acts_leave_by_themselves() {
    let (_runtime, relay) = start_relay("127.0.0.1:0", &RelayKey::generate().unwrap());
    let (alice, bob) = (User::new(), User::new());
    connect(&relay, &alice, &bob);
    bob.send(0, "oops");
    alice.wait_text();
    wait_arrived(&bob);
    let last = |user: &User| user.chats().swap_remove(0).last.unwrap();
    let (theirs, ours) = (last(&alice), last(&bob));
    let conversation = |user: &User| user.chats().swap_remove(0).conversation.unwrap();
    let chat = conversation(&alice);
    let react = |client: &mut Client| client.react(&chat, theirs.number, "👍");
    alice.messenger.change(react).unwrap();
    bob.wait_until(|bob| last(bob).reactions.len() == 1);
    let chat = conversation(&bob);
    let delete = |client: &mut Client| client.delete_message(&chat, ours.number);
    bob.messenger.change(delete).unwrap();
    alice.wait_until(|alice| last(alice).content == Content::Deleted);
}

#[test]
fn a_profile_reaches_the_other_side_at_once() {
    let (_runtime, relay) = start_relay("127.0.0.1:0", &RelayKey::generate().unwrap());
    let (alice, bob) = (User::new(), User::new());
    connect(&relay, &alice, &bob);
    alice.messenger.set_profile_name("Alice").unwrap();
    alice.messenger.set_profile_picture(b"a face").unwrap();
    while bob.chats()[0].picture.is_none() {
        bob.wait(|update| matches!(update, Update::Received(Event::Named(_))).then_some(()));
    }
    assert_eq!(bob.chats()[0].peer_name, "Alice");
}

#[test]
fn only_a_relay_that_answers_is_added() {
    let (runtime, relay) = start_relay("127.0.0.1:0", &RelayKey::generate().unwrap());
    let user = User::new();
    let known = || user.messenger.with_client(Client::relays).unwrap().len();
    // Another relay at the same place.
    let other = RelayAddress::new([1; 32], relay.host()).unwrap();
    let refused = user.messenger.add_relay(&other);
    assert!(matches!(refused, Err(Error::Relay(relay::Error::WrongKey))));
    assert_eq!(known(), 0);
    user.messenger.add_relay(&relay).unwrap();
    assert_eq!(known(), 1);
    drop(runtime);
    user.messenger
        .with_client(|client| client.remove_relay(&relay))
        .unwrap();
    assert!(user.messenger.add_relay(&relay).is_err());
    assert_eq!(known(), 0);
}
