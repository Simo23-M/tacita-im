//! Files between real clients, through a real relay.

mod common;

use std::time::Duration;

use common::{User, connect, start_limited_relay, start_relay};
use tacita_core::client::files::{FileState, Manner};
use tacita_core::client::{Event, Message};
use tacita_core::media::{About, Format, Kind, PART};
use tacita_net::messenger::{Error, Messenger, Update};
use tacita_net::relay;
use tacita_relay::limits::{Budget, Limits};
use tacita_relay::store::Store;
use tacita_relay::tls::RelayKey;

fn photo(caption: &str) -> About {
    About {
        kind: Kind::Photo,
        format: Format::Jpeg,
        width: 640,
        height: 480,
        duration: 0,
        preview: Vec::new(),
        caption: caption.into(),
        name: String::new(),
    }
}

fn send(user: &User, data: &[u8]) -> Result<(), Error> {
    let conversation = user.chats()[0].conversation.clone().unwrap();
    user.messenger
        .send_file(&conversation, photo(""), data, Manner::default())
}

fn last(messenger: &Messenger) -> Option<Message> {
    let last = messenger.with_client(|client| Ok(client.chats()?[0].last.clone()));
    last.unwrap()
}

fn wait_here(user: &User) -> Vec<u8> {
    let here = |message: Message| message.file == Some(FileState::Here);
    while !last(&user.messenger).is_some_and(here) {
        user.wait(|update| matches!(update, Update::Received(_)).then_some(()));
    }
    let message = last(&user.messenger).unwrap().number;
    user.messenger
        .with_client(|client| client.file(message))
        .unwrap()
}

#[test]
fn a_file_arrives_whole() {
    let (_runtime, relay) = start_relay("127.0.0.1:0", &RelayKey::generate().unwrap());
    let (alice, bob) = (User::new(), User::new());
    connect(&relay, &alice, &bob);
    let data: Vec<u8> = (0..2 * PART + 9).map(|n| (n / 7) as u8).collect();
    send(&alice, &data).unwrap();
    assert!(wait_here(&bob) == data);
    alice.wait_sent();
    assert!(!last(&alice.messenger).unwrap().waiting);
    send(&bob, b"grazie").unwrap();
    while last(&alice.messenger).unwrap().outgoing {
        alice.wait(|update| matches!(update, Update::Received(_)).then_some(()));
    }
    assert_eq!(wait_here(&alice), b"grazie");
}

#[test]
fn messages_do_not_wait_for_a_file_that_has_no_room() {
    let limits = Limits {
        files: Budget {
            amount: 20_000,
            refill: Duration::from_secs(5),
        },
        ..Limits::default()
    };
    let key = RelayKey::generate().unwrap();
    let (_runtime, relay) = start_limited_relay("127.0.0.1:0", &key, Store::in_memory(), limits);
    let (alice, bob) = (User::new(), User::new());
    connect(&relay, &alice, &bob);
    // This one never fits, and the others go past it.
    send(&alice, &[1; 20_000]).unwrap();
    send(&alice, b"one").unwrap();
    assert_eq!(wait_here(&bob), b"one");
    send(&alice, b"two").unwrap();
    alice.send(0, "arriva una foto");
    assert_eq!(bob.wait_text(), "arriva una foto");
    // It leaves by itself when there is room again.
    bob.wait(|update| matches!(update, Update::Received(Event::Message(..))).then_some(()));
    assert_eq!(wait_here(&bob), b"two");
}

#[test]
fn a_relay_without_files_is_recognised() {
    let (_runtime, relay) = common::start_old_relay("/f/");
    let (alice, bob) = (User::new(), User::new());
    connect(&relay, &alice, &bob);
    let error = send(&alice, b"one");
    assert!(matches!(error, Err(Error::Relay(relay::Error::TooOld))));
    // Nothing remains of it.
    alice.send(0, "ciao");
    assert_eq!(bob.wait_text(), "ciao");
    let history = alice
        .messenger
        .with_client(|client| {
            let conversation = client.conversations()?.remove(0);
            client.history(&conversation, 9)
        })
        .unwrap();
    assert_eq!(history.len(), 1);
}
