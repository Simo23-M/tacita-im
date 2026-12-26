//! Real clients talking through a real relay.

mod common;

use common::{User, connect, start_relay, start_relay_with};
use tacita_core::address::RelayAddress;
use tacita_core::client::Client;
use tacita_net::messenger::{Error, Update};
use tacita_net::relay;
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
