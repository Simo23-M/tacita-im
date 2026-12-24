//! The first milestone: two clients exchange messages through a real relay.
//! Fails until steps 1 to 3 of the core are implemented.

use tacita_cli::relay::Relay;
use tacita_cli::session::{Event, Session};
use tacita_core::invite::Invite;
use tokio::runtime::Runtime;

/// Runs a relay until the returned runtime is dropped.
fn start_relay(host: &str) -> (Runtime, String) {
    let runtime = Runtime::new().unwrap();
    let listener = runtime
        .block_on(tokio::net::TcpListener::bind(host))
        .unwrap();
    let host = listener.local_addr().unwrap().to_string();
    runtime.spawn(async { axum::serve(listener, tacita_relay::app()).await });
    (runtime, host)
}

/// Fetches, processes and confirms one envelope.
fn receive(session: &mut Session) -> Option<Event> {
    let (relay, queue, key) = session.receiver();
    let (id, payload) = relay.fetch(queue, key).unwrap().unwrap();
    let event = session.receive(id, &payload).unwrap();
    relay.confirm(queue, key, id).unwrap();
    event
}

#[test]
fn two_clients_exchange_messages() {
    let (_runtime, host) = start_relay("127.0.0.1:0");
    let (mut alice, invite) = Session::invite(Relay::new(&host)).unwrap();
    assert!(alice.write("too early").is_err());

    // The invite travels as text, as it does between two computers.
    let invite: Invite = invite.to_string().parse().unwrap();
    let mut bob = Session::join(Relay::new(&host), &invite).unwrap();
    assert_eq!(bob.peer(), Some(alice.identity()));
    bob.write("ciao").unwrap();
    bob.flush().unwrap();
    assert_eq!(bob.unsent(), 0);

    assert_eq!(receive(&mut alice), None);
    assert_eq!(receive(&mut alice), Some(Event::Connected(bob.identity())));
    assert_eq!(receive(&mut alice), Some(Event::Text("ciao".into())));

    alice.write("eccomi").unwrap();
    alice.flush().unwrap();
    assert_eq!(receive(&mut bob), Some(Event::Text("eccomi".into())));
}

#[test]
fn messages_survive_a_relay_restart() {
    let (runtime, host) = start_relay("127.0.0.1:0");
    let (mut alice, invite) = Session::invite(Relay::new(&host)).unwrap();
    let mut bob = Session::join(Relay::new(&host), &invite).unwrap();
    drop(runtime);

    bob.write("ciao").unwrap();
    assert!(bob.flush().is_err());
    assert_eq!(bob.unsent(), 3); // welcome, reply address, text

    // The new relay has forgotten the queue, so Alice's client creates it again.
    let (_runtime, _) = start_relay(&host);
    assert!(bob.flush().is_err());
    let (relay, queue, key) = alice.receiver();
    relay.create_queue(queue, key).unwrap();
    bob.flush().unwrap();
    assert_eq!(bob.unsent(), 0);

    receive(&mut alice);
    receive(&mut alice);
    assert_eq!(receive(&mut alice), Some(Event::Text("ciao".into())));
}

#[test]
fn an_invite_to_another_relay_is_refused() {
    let (_runtime, host) = start_relay("127.0.0.1:0");
    let (_alice, invite) = Session::invite(Relay::new(&host)).unwrap();
    let error = Session::join(Relay::new("other.example"), &invite)
        .err()
        .unwrap();
    assert!(error.to_string().contains("different relay"));
}
