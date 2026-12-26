//! The first milestone: two clients exchange messages through a real relay.

mod common;

use std::path::Path;

use common::start_relay;
use tacita_cli::session::Session;
use tacita_core::address::RelayAddress;
use tacita_core::client::{Client, Event};
use tacita_core::content::Content;
use tacita_core::invite::Invite;
use tacita_core::store::{Secret, Store};
use tacita_relay::tls::RelayKey;

fn client(database: &Path) -> Client {
    Client::open(Store::open(database, &Secret::Key([7; 32])).unwrap()).unwrap()
}

fn temporary_client() -> Client {
    Client::open(Store::in_memory().unwrap()).unwrap()
}

/// Fetches, processes and confirms one envelope.
fn receive(session: &mut Session) -> Option<Event> {
    let (relay, queue, key) = session.receiver();
    let (id, payload) = relay.fetch(queue, key).unwrap().unwrap();
    let event = session.receive(id, &payload).unwrap();
    relay.confirm(queue, key, id).unwrap();
    event
}

fn receive_text(session: &mut Session) -> String {
    match receive(session) {
        Some(Event::Message(_, Content::Text(text))) => text,
        _ => panic!("not a text"),
    }
}

#[test]
fn two_clients_exchange_messages() {
    let key = RelayKey::generate().unwrap();
    let (_runtime, relay) = start_relay("127.0.0.1:0", &key);
    let mut alice = Session::invite(temporary_client(), &relay).unwrap();
    let invite = alice.pending_invite().unwrap().unwrap();
    assert!(alice.write("too early").is_err());

    // The invite travels as text, as it does between two computers.
    let invite: Invite = invite.to_string().parse().unwrap();
    let mut bob = Session::join(temporary_client(), &relay, &invite).unwrap();
    assert_eq!(bob.peer().unwrap(), Some(alice.identity().unwrap()));
    bob.write("ciao").unwrap();
    bob.flush().unwrap();
    assert_eq!(bob.unsent().unwrap(), 0);

    assert!(receive(&mut alice).is_none());
    assert!(matches!(receive(&mut alice), Some(Event::Connected(_))));
    assert_eq!(alice.peer().unwrap(), Some(bob.identity().unwrap()));
    assert!(alice.pending_invite().unwrap().is_none());
    assert_eq!(receive_text(&mut alice), "ciao");

    alice.write("eccomi").unwrap();
    alice.flush().unwrap();
    assert_eq!(receive_text(&mut bob), "eccomi");
}

#[test]
fn messages_survive_a_relay_restart() {
    let key = RelayKey::generate().unwrap();
    let (runtime, relay) = start_relay("127.0.0.1:0", &key);
    let mut alice = Session::invite(temporary_client(), &relay).unwrap();
    let invite = alice.pending_invite().unwrap().unwrap();
    let mut bob = Session::join(temporary_client(), &relay, &invite).unwrap();
    drop(runtime);

    bob.write("ciao").unwrap();
    assert!(bob.flush().is_err());
    assert_eq!(bob.unsent().unwrap(), 3); // welcome, reply address, text

    // The new relay has forgotten the queue, so Alice's client creates it again.
    let (_runtime, _) = start_relay(relay.host(), &key);
    assert!(bob.flush().is_err());
    let (server, queue, read_key) = alice.receiver();
    server.create_queue(queue, read_key).unwrap();
    bob.flush().unwrap();
    assert_eq!(bob.unsent().unwrap(), 0);

    receive(&mut alice);
    receive(&mut alice);
    assert_eq!(receive_text(&mut alice), "ciao");
}

#[test]
fn conversations_survive_closing_both_programs() {
    let folder = tempfile::tempdir().unwrap();
    let (a, b) = (folder.path().join("a"), folder.path().join("b"));
    let key = RelayKey::generate().unwrap();
    let (runtime, relay) = start_relay("127.0.0.1:0", &key);

    let mut alice = Session::invite(client(&a), &relay).unwrap();
    let invite = alice.pending_invite().unwrap().unwrap();
    drop(alice);
    let mut bob = Session::join(client(&b), &relay, &invite).unwrap();
    bob.write("ciao").unwrap();
    drop(bob);

    // Reopened while the relay is down: nothing is lost.
    drop(runtime);
    let mut bob = Session::open(client(&b)).unwrap();
    assert!(bob.flush().is_err());
    drop(bob);

    let (_runtime, _) = start_relay(relay.host(), &key);
    let mut alice = Session::open(client(&a)).unwrap();
    assert!(alice.pending_invite().unwrap() == Some(invite));
    Session::open(client(&b)).unwrap().flush().unwrap();
    receive(&mut alice);
    receive(&mut alice);
    assert_eq!(receive_text(&mut alice), "ciao");
    drop(alice);

    let mut alice = Session::open(client(&a)).unwrap();
    assert_eq!(alice.history(10).unwrap().len(), 1);
    alice.write("eccomi").unwrap();
    alice.flush().unwrap();
    let mut bob = Session::open(client(&b)).unwrap();
    assert_eq!(receive_text(&mut bob), "eccomi");
}

#[test]
fn a_folder_holds_one_conversation() {
    let key = RelayKey::generate().unwrap();
    let (_runtime, relay) = start_relay("127.0.0.1:0", &key);
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("a");
    assert!(Session::open(client(&path)).is_err());
    drop(Session::invite(client(&path), &relay).unwrap());
    let error = Session::invite(client(&path), &relay).err().unwrap();
    assert!(error.to_string().contains("already"));
}

#[test]
fn an_unreachable_relay_leaves_nothing_behind() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("a");
    // Port 1 is reserved and nothing listens on it.
    let nobody = RelayAddress::new([1; 32], "127.0.0.1:1").unwrap();
    assert!(Session::invite(client(&path), &nobody).is_err());
    assert!(client(&path).mailboxes().unwrap().is_empty());
}

#[test]
fn an_invite_to_another_relay_is_refused() {
    let key = RelayKey::generate().unwrap();
    let (_runtime, relay) = start_relay("127.0.0.1:0", &key);
    let mut alice = Session::invite(temporary_client(), &relay).unwrap();
    let invite = alice.pending_invite().unwrap().unwrap();
    let (_other, elsewhere) = start_relay("127.0.0.1:0", &key);
    let error = Session::join(temporary_client(), &elsewhere, &invite)
        .err()
        .unwrap();
    assert!(error.to_string().contains("different relay"));
}
