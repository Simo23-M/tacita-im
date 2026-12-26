//! What a curious relay could learn from the connections it receives.

mod common;

use std::collections::{HashMap, HashSet};
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};

use axum::extract::connect_info::Connected;
use axum::extract::{ConnectInfo, Request};
use axum::middleware::{self, Next};
use axum::serve::IncomingStream;
use common::{User, connect};
use tacita_core::address::RelayAddress;
use tacita_relay::store::Store;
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
    let app = tacita_relay::app(Store::in_memory()).layer(middleware::from_fn(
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

    let (alice, bob, carol) = (User::new(), User::new(), User::new());
    connect(&relay, &alice, &bob);
    connect(&relay, &alice, &carol);
    for (chat, friend) in [(0, &bob), (1, &carol)] {
        alice.send(chat, "ciao");
        assert_eq!(friend.wait_text(), "ciao");
        friend.send(0, "eccomi");
        assert_eq!(alice.wait_text(), "eccomi");
    }
    alice.messenger.refresh().unwrap();
    alice.send(0, "a dopo");
    assert_eq!(bob.wait_text(), "a dopo");

    let seen = seen.lock().unwrap();
    let queues: HashSet<_> = seen.values().flatten().collect();
    assert_eq!(queues.len(), 4); // Two for each chat.
    for queues in seen.values() {
        assert_eq!(queues.len(), 1);
    }
}
