//! What a curious relay could learn from the connections it receives.

use std::collections::{HashMap, HashSet};
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};

use axum::extract::connect_info::Connected;
use axum::extract::{ConnectInfo, Request};
use axum::middleware::{self, Next};
use axum::serve::IncomingStream;
use tacita_cli::session::Session;
use tacita_core::address::RelayAddress;
use tacita_core::client::Client;
use tacita_core::store::Store;
use tacita_relay::tls::{RelayKey, TlsListener};

/// The client's port identifies the connection.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct Connection(SocketAddr);

impl Connected<IncomingStream<'_, TlsListener>> for Connection {
    fn connect_info(stream: IncomingStream<'_, TlsListener>) -> Self {
        Self(*stream.remote_addr())
    }
}

#[test]
fn no_connection_touches_two_queues() {
    let seen: Arc<Mutex<HashMap<Connection, HashSet<String>>>> = Arc::default();
    let record = seen.clone();
    let app = tacita_relay::app().layer(middleware::from_fn(
        move |ConnectInfo(client): ConnectInfo<Connection>, request: Request, next: Next| {
            let queue = request.uri().path().split('/').nth(2);
            // The first request only checks that the relay is there.
            if let Some(queue) = queue {
                let mut seen = record.lock().unwrap();
                seen.entry(client).or_default().insert(queue.to_owned());
            }
            next.run(request)
        },
    ));
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let listener = runtime
        .block_on(tokio::net::TcpListener::bind("127.0.0.1:0"))
        .unwrap();
    let host = listener.local_addr().unwrap().to_string();
    let key = RelayKey::generate().unwrap();
    let relay = RelayAddress::new(key.public(), &host).unwrap();
    let listener = TlsListener::new(listener, &key).unwrap();
    let service = app.into_make_service_with_connect_info::<Connection>();
    runtime.spawn(async { axum::serve(listener, service).await });

    let client = || Client::open(Store::in_memory().unwrap()).unwrap();
    let mut alice = Session::invite(client(), &relay).unwrap();
    let invite = alice.pending_invite().unwrap().unwrap();
    let mut bob = Session::join(client(), &relay, &invite).unwrap();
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
