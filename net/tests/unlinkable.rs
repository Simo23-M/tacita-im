//! What a curious relay could learn from the connections it receives.

mod common;

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

use axum::extract::{ConnectInfo, Request};
use axum::middleware::{self, Next};
use common::{User, connect};
use tacita_core::address::RelayAddress;
use tacita_core::client::Event;
use tacita_core::client::files::Manner;
use tacita_net::messenger::Update;
use tacita_relay::Peer;
use tacita_relay::limits::{Clients, Limits};
use tacita_relay::store::Store;
use tacita_relay::tls::{RelayKey, TlsListener};

#[test]
fn no_connection_touches_two_queues() {
    // The port of the peer identifies the connection.
    let seen: Arc<Mutex<HashMap<Peer, HashSet<String>>>> = Arc::default();
    let record = seen.clone();
    let clients = Clients::new(Limits::default());
    let app = tacita_relay::app(
        Store::in_memory(),
        tacita_relay::files::Files::in_memory(),
        clients.clone(),
    )
    .layer(middleware::from_fn(
        move |ConnectInfo(client): ConnectInfo<Peer>, request: Request, next: Next| {
            // The first letter says whether it is a queue or a part of a file.
            let queue = request.uri().path().strip_prefix('/');
            let queue = queue.and_then(|path| path.get(..34));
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
    let listener = TlsListener::new(listener, &key, clients).unwrap();
    runtime.spawn(tacita_relay::serve(listener, app));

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

    let about = tacita_core::media::About {
        kind: tacita_core::media::Kind::Voice,
        format: tacita_core::media::Format::Ogg,
        width: 0,
        height: 0,
        duration: 1000,
        preview: Vec::new(),
        caption: String::new(),
        name: String::new(),
    };
    for chat in [0, 1] {
        let conversation = alice.chats()[chat].conversation.clone().unwrap();
        let messenger = &alice.messenger;
        messenger
            .send_file(&conversation, about.clone(), b"voice", Manner::default())
            .unwrap();
    }
    for friend in [&bob, &carol] {
        let here = |update| matches!(update, Update::Received(Event::File(_)));
        friend.wait(|update| here(update).then_some(()));
    }

    let seen = seen.lock().unwrap();
    let queues: HashSet<_> = seen.values().flatten().collect();
    // Two queues for each chat, and two files of one part.
    assert_eq!(queues.len(), 4 + 2);
    for queues in seen.values() {
        assert_eq!(queues.len(), 1);
    }
}
