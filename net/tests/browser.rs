//! A browser shows the chats of a device, through a real relay.

mod common;

use std::path::Path;
use std::sync::mpsc::{self, Receiver};
use std::time::Duration;

use common::start_old_relay;
use futures_util::{SinkExt as _, StreamExt as _};
use tacita_browser::{Browser, Code, Received};
use tacita_core::address::RelayAddress;
use tacita_net::browser::{BrowserLink, Ending, Event};
use tacita_net::relay;
use tacita_relay::files::Files;
use tacita_relay::limits::{Clients, Limits};
use tacita_relay::page::Page;
use tacita_relay::store::Store;
use tacita_relay::tls::{RelayKey, TlsListener};
use tokio::net::{TcpListener, TcpStream};
use tokio::runtime::Runtime;
use tokio::time::timeout;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};

const LONG: Duration = Duration::from_secs(20);

struct Relay {
    runtime: Runtime,
    address: RelayAddress,
    page: String,
}

/// A relay that also serves the page, on these addresses.
fn start(key: &RelayKey, relay: &str, page: &str) -> Relay {
    let runtime = Runtime::new().unwrap();
    let bind = |address: &str| runtime.block_on(TcpListener::bind(address)).unwrap();
    let (tcp, web) = (bind(relay), bind(page));
    let host = tcp.local_addr().unwrap().to_string();
    let page = web.local_addr().unwrap().to_string();
    let clients = Clients::new(Limits::default());
    let files = Page {
        files: Path::new(".").to_owned(),
        relay: key.public(),
    };
    let (store, none) = (Store::in_memory(), Files::in_memory());
    let (app, routes) = tacita_relay::app_with_page(store, none, clients.clone(), &files);
    let listener = TlsListener::new(tcp, key, clients).unwrap();
    runtime.spawn(tacita_relay::serve(listener, app));
    runtime.spawn(tacita_relay::serve(web, routes));
    Relay {
        address: RelayAddress::new(key.public(), &host).unwrap(),
        runtime,
        page,
    }
}

/// What the page does, without a browser around it.
struct Tab {
    browser: Browser,
    socket: Option<WebSocketStream<MaybeTlsStream<TcpStream>>>,
}

impl Tab {
    fn new(relay: &Relay) -> Self {
        let mut tab = Self {
            browser: Browser::new(*relay.address.key()).unwrap(),
            socket: None,
        };
        tab.connect(relay);
        tab
    }

    fn connect(&mut self, relay: &Relay) {
        let room = self.browser.code().room();
        let room: String = room.iter().map(|byte| format!("{byte:02x}")).collect();
        let url = format!("ws://{}/browser/{room}", relay.page);
        let hi = self.browser.enter();
        self.socket = Some(relay.runtime.block_on(async {
            let mut socket = tokio_tungstenite::connect_async(url).await.unwrap().0;
            socket.send(Message::binary(hi)).await.unwrap();
            socket
        }));
    }

    fn send(&mut self, relay: &Relay, message: &[u8]) {
        for packet in self.browser.seal(message).unwrap() {
            self.say(relay, packet);
        }
    }

    fn say(&mut self, relay: &Relay, packet: Vec<u8>) {
        let sent = self.socket.as_mut().unwrap().send(Message::binary(packet));
        relay.runtime.block_on(sent).unwrap();
    }

    /// Answers what must be answered, until it is linked or a message arrives.
    fn receive(&mut self, relay: &Relay) -> Option<Vec<u8>> {
        loop {
            let next = self.socket.as_mut().unwrap().next();
            let next = relay.runtime.block_on(async { timeout(LONG, next).await });
            let Message::Binary(packet) = next.unwrap().unwrap().unwrap() else {
                continue;
            };
            match self.browser.receive(&packet).unwrap() {
                Received::Nothing => {}
                Received::Reply(answer) => self.say(relay, answer),
                Received::Linked => {
                    let proof = self.browser.proof().unwrap();
                    self.say(relay, proof);
                    return None;
                }
                Received::Message(message) => return Some(message),
            }
        }
    }
}

fn link(relay: &Relay, code: &Code) -> (BrowserLink, Receiver<Event>) {
    let (sender, events) = mpsc::channel();
    let tell = move |event| drop(sender.send(event));
    let link = BrowserLink::start(relay.address.clone(), code, tell).unwrap();
    (link, events)
}

fn next(events: &Receiver<Event>) -> Event {
    events.recv_timeout(LONG).unwrap()
}

#[test]
fn a_page_and_a_device_talk() {
    let key = RelayKey::generate().unwrap();
    let relay = start(&key, "127.0.0.1:0", "127.0.0.1:0");
    let mut tab = Tab::new(&relay);
    let code: Code = tab.browser.code().to_string().parse().unwrap();
    let (phone, events) = link(&relay, &code);
    phone.send(b"too early".to_vec());
    assert_eq!(tab.receive(&relay), None);
    assert!(matches!(next(&events), Event::Linked));
    tab.send(&relay, b"chats?");
    assert!(matches!(next(&events), Event::Message(message) if message == b"chats?"));
    // As large as a photo.
    let photo = vec![7; 700_000];
    phone.send(photo.clone());
    phone.send(b"and this".to_vec());
    assert!(tab.receive(&relay) == Some(photo));
    assert_eq!(tab.receive(&relay).unwrap(), b"and this");

    // The page loses its connection and comes back.
    tab.connect(&relay);
    assert_eq!(tab.receive(&relay), None);
    assert!(matches!(next(&events), Event::Away));
    assert!(matches!(next(&events), Event::Linked));
    // Then the relay starts again, and both do.
    let (host, page) = (relay.address.host().to_owned(), relay.page.clone());
    drop(relay);
    assert!(matches!(next(&events), Event::Away));
    let relay = start(&key, &host, &page);
    tab.connect(&relay);
    assert_eq!(tab.receive(&relay), None);
    assert!(matches!(next(&events), Event::Linked));
    phone.send(b"still here".to_vec());
    assert_eq!(tab.receive(&relay).unwrap(), b"still here");

    // The relay invents something.
    tab.say(&relay, vec![3; 600]);
    assert!(matches!(next(&events), Event::Away));
    assert_eq!(tab.receive(&relay), None);
    assert!(matches!(next(&events), Event::Linked));

    phone.send(b"goodbye".to_vec());
    phone.close();
    assert_eq!(tab.receive(&relay).unwrap(), b"goodbye");
    assert!(matches!(next(&events), Event::Over(Ending::Closed)));
}

#[test]
fn the_page_can_come_later() {
    let key = RelayKey::generate().unwrap();
    let relay = start(&key, "127.0.0.1:0", "127.0.0.1:0");
    let mut tab = Tab::new(&relay);
    // It has lost its connection while the code was being read.
    tab.socket = None;
    let (_phone, events) = link(&relay, tab.browser.code());
    std::thread::sleep(Duration::from_millis(300));
    tab.connect(&relay);
    assert_eq!(tab.receive(&relay), None);
    assert!(matches!(next(&events), Event::Linked));
}

#[test]
fn an_old_relay_shows_no_chats() {
    let (_runtime, address) = start_old_relay("/b/");
    let browser = Browser::new(*address.key()).unwrap();
    let (sender, events) = mpsc::channel();
    let tell = move |event| drop(sender.send(event));
    let _link = BrowserLink::start(address, browser.code(), tell).unwrap();
    let Event::Over(Ending::Failed(error)) = next(&events) else {
        panic!("it cannot work");
    };
    assert!(matches!(error, relay::Error::TooOld));
}
