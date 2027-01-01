#![allow(dead_code, reason = "each test file uses some of these")]

use std::net::SocketAddr;
use std::path::Path;
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

use tacita_core::address::RelayAddress;
use tacita_core::client::{Chat, Client, Event};
use tacita_core::content::Content;
use tacita_core::store::Secret;
use tacita_net::messenger::{Messenger, Update};
use tacita_relay::files::Files;
use tacita_relay::limits::{Clients, Limits};
use tacita_relay::store::Store;
use tacita_relay::tls::{RelayKey, TlsListener};
use tokio::runtime::Runtime;

/// Runs a relay until the returned runtime is dropped.
pub fn start_relay(host: &str, key: &RelayKey) -> (Runtime, RelayAddress) {
    start_relay_with(host, key, Store::in_memory())
}

pub fn start_relay_with(host: &str, key: &RelayKey, store: Store) -> (Runtime, RelayAddress) {
    start_limited_relay(host, key, store, Limits::default())
}

pub fn start_limited_relay(
    host: &str,
    key: &RelayKey,
    store: Store,
    limits: Limits,
) -> (Runtime, RelayAddress) {
    let clients = Clients::new(limits);
    let app = tacita_relay::app(store, Files::in_memory(), clients.clone());
    serve(host, key, clients, app)
}

/// The one where people register.
pub fn start_global_relay() -> (Runtime, RelayAddress) {
    let key = RelayKey::generate().unwrap();
    let store = Store::in_memory().keep_names();
    start_limited_relay("127.0.0.1:0", &key, store, Limits::global())
}

/// A relay that answers 404 where the path starts with `missing`, as those from before
/// it existed.
pub fn start_old_relay(missing: &'static str) -> (Runtime, RelayAddress) {
    let clients = Clients::new(Limits::default());
    let app = tacita_relay::app(Store::in_memory(), Files::in_memory(), clients.clone());
    let app = app.layer(axum::middleware::from_fn(
        move |request: axum::extract::Request, next: axum::middleware::Next| async move {
            if request.uri().path().starts_with(missing) {
                return Err(axum::http::StatusCode::NOT_FOUND);
            }
            Ok(next.run(request).await)
        },
    ));
    let key = RelayKey::generate().unwrap();
    serve("127.0.0.1:0", &key, clients, app)
}

fn serve(
    host: &str,
    key: &RelayKey,
    clients: Clients,
    app: axum::Router,
) -> (Runtime, RelayAddress) {
    let runtime = Runtime::new().unwrap();
    let tcp = runtime
        .block_on(tokio::net::TcpListener::bind(host))
        .unwrap();
    let host = tcp.local_addr().unwrap().to_string();
    let listener = TlsListener::new(tcp, key, clients).unwrap();
    runtime.spawn(tacita_relay::serve(listener, app));
    (runtime, RelayAddress::new(key.public(), &host).unwrap())
}

/// A running messenger and what it reported.
pub struct User {
    pub messenger: Messenger,
    updates: Receiver<Update>,
}

impl User {
    pub fn new() -> Self {
        Self::start(Client::open(tacita_core::store::Store::in_memory().unwrap()).unwrap())
    }

    /// With an app whose global relay is this one.
    pub fn on(global: &RelayAddress) -> Self {
        let store = tacita_core::store::Store::in_memory().unwrap();
        Self::start(
            Client::open(store)
                .unwrap()
                .with_global(global.clone())
                .unwrap(),
        )
    }

    /// Continues from a file.
    pub fn open(path: &Path) -> Self {
        let store = tacita_core::store::Store::open(path, &Secret::Key([7; 32]));
        Self::start(Client::open(store.unwrap()).unwrap())
    }

    pub fn start(client: Client) -> Self {
        Self::start_asking(client, Vec::new())
    }

    /// Asks these DNS servers.
    pub fn start_asking(client: Client, resolvers: Vec<SocketAddr>) -> Self {
        let (sender, updates) = mpsc::channel();
        let on_update = move |update| {
            let _ = sender.send(update);
        };
        Self {
            messenger: Messenger::start_asking(client, resolvers, on_update).unwrap(),
            updates,
        }
    }

    pub fn chats(&self) -> Vec<Chat> {
        self.messenger.with_client(Client::chats).unwrap()
    }

    /// Sends in the chat at this position in the list.
    pub fn send(&self, chat: usize, text: &str) {
        let conversation = self.chats()[chat].conversation.clone().unwrap();
        self.messenger.send(&conversation, text).unwrap();
    }

    pub fn unsent(&self) -> usize {
        self.messenger.with_client(Client::unsent).unwrap()
    }

    /// What has arrived and nobody has waited for.
    pub fn received(&self) -> Vec<Update> {
        self.updates.try_iter().collect()
    }

    /// Waits for an update that `pick` accepts, ignoring the others.
    #[track_caller]
    pub fn wait<T>(&self, pick: impl Fn(Update) -> Option<T>) -> T {
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            if let Some(found) = pick(self.updates.recv_timeout(left).unwrap()) {
                return found;
            }
        }
    }

    /// Waits for something that updates bring about, now or later.
    #[track_caller]
    pub fn wait_until(&self, done: impl Fn(&Self) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(20);
        while !done(self) {
            assert!(Instant::now() < deadline);
            let _ = self.updates.recv_timeout(Duration::from_millis(100));
        }
    }

    pub fn wait_connected(&self) {
        self.wait(|update| matches!(update, Update::Received(Event::Connected(_))).then_some(()));
    }

    pub fn wait_text(&self) -> String {
        self.wait(|update| match update {
            Update::Received(Event::Message(_, content)) => match content.into_body() {
                Content::Text(text) => Some(text),
                _ => None,
            },
            _ => None,
        })
    }

    pub fn wait_sent(&self) {
        while self.unsent() > 0 {
            self.wait(|update| matches!(update, Update::Sent).then_some(()));
        }
    }
}

/// Connects two users. The invite travels as text, as it does between two people.
pub fn connect(relay: &RelayAddress, inviter: &User, guest: &User) {
    let invite = inviter.messenger.invite(relay).unwrap().to_string();
    let invite = invite.parse().unwrap();
    guest.messenger.accept(&invite, relay).unwrap();
    inviter.wait_connected();
}

/// Makes a new device one of those of `first`.
pub fn link(relay: &RelayAddress, first: &User) -> User {
    link_new(relay, first, User::new())
}

/// The same, with a device that is there already.
pub fn link_new(relay: &RelayAddress, first: &User, new: User) -> User {
    let code = first.messenger.start_linking(relay).unwrap().to_string();
    let digits = new.messenger.link_to(&code.parse().unwrap(), "PC").unwrap();
    let candidate = first.wait(|_| {
        let candidates = first.messenger.with_client(Client::candidates).unwrap();
        candidates.into_iter().next()
    });
    assert_eq!(candidate.code, digits);
    first.messenger.approve(candidate.number, "Phone").unwrap();
    new.wait_until(|new| new.messenger.with_client(Client::devices).unwrap().len() == 2);
    first.messenger.stop_linking().unwrap();
    new
}
