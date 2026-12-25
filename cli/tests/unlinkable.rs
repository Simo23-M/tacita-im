//! What a curious relay could learn from the connections it receives.

use std::collections::{HashMap, HashSet};
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};

use axum::extract::{ConnectInfo, Request};
use axum::middleware::{self, Next};
use tacita_cli::relay::Relay;
use tacita_cli::session::Session;

#[test]
fn no_connection_touches_two_queues() {
    // The client's port identifies the connection.
    let seen: Arc<Mutex<HashMap<SocketAddr, HashSet<String>>>> = Arc::default();
    let record = seen.clone();
    let app = tacita_relay::app().layer(middleware::from_fn(
        move |ConnectInfo(client): ConnectInfo<SocketAddr>, request: Request, next: Next| {
            let queue = request.uri().path().split('/').nth(2).unwrap().to_owned();
            let mut seen = record.lock().unwrap();
            seen.entry(client).or_default().insert(queue);
            next.run(request)
        },
    ));
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let listener = runtime
        .block_on(tokio::net::TcpListener::bind("127.0.0.1:0"))
        .unwrap();
    let host = listener.local_addr().unwrap().to_string();
    let service = app.into_make_service_with_connect_info::<SocketAddr>();
    runtime.spawn(async { axum::serve(listener, service).await });

    let (mut alice, invite) = Session::invite(Relay::new(&host)).unwrap();
    let mut bob = Session::join(Relay::new(&host), &invite).unwrap();
    bob.flush().unwrap();
    let receive = |session: &mut Session| {
        let (relay, queue, key) = session.receiver();
        let (id, payload) = relay.fetch(queue, key).unwrap().unwrap();
        session.receive(id, &payload).unwrap();
        relay.confirm(queue, key, id).unwrap();
    };
    receive(&mut alice);
    receive(&mut alice);
    alice.write("ciao").unwrap();
    alice.flush().unwrap();
    receive(&mut bob);
    bob.write("eccomi").unwrap();
    bob.flush().unwrap();
    receive(&mut alice);

    let seen = seen.lock().unwrap();
    let queues: HashSet<_> = seen.values().flatten().collect();
    assert_eq!(queues.len(), 2);
    for queues in seen.values() {
        assert_eq!(queues.len(), 1);
    }
}
