//! What browsers and devices find on a relay that also serves the page.

use std::time::Duration;

use futures_util::{SinkExt as _, StreamExt as _};
use tacita_relay::files::Files;
use tacita_relay::limits::{Clients, Limits};
use tacita_relay::page::Page;
use tacita_relay::store::Store;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::{TcpListener, TcpStream};
use tokio::time::{Instant, timeout};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};

const ROOM: &str = "00112233445566778899aabbccddeeff";

type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;

struct Both {
    /// Where devices go, and browsers.
    relay: String,
    page: String,
    _files: tempfile::TempDir,
}

async fn start(limits: Limits) -> Both {
    let files = tempfile::tempdir().unwrap();
    std::fs::write(files.path().join("index.html"), "<p>the page").unwrap();
    std::fs::write(files.path().join("a.wasm"), "code").unwrap();
    let page = Page {
        files: files.path().to_owned(),
        relay: [0xab; 32],
    };
    let clients = Clients::new(limits);
    let (app, routes) =
        tacita_relay::app_with_page(Store::in_memory(), Files::in_memory(), clients, &page);
    let mut addresses = Vec::new();
    for router in [app, routes] {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        addresses.push(listener.local_addr().unwrap().to_string());
        tokio::spawn(tacita_relay::serve(listener, router));
    }
    let page = addresses.remove(1);
    Both {
        relay: addresses.remove(0),
        page,
        _files: files,
    }
}

async fn ask(address: &str, path: &str) -> String {
    let mut stream = TcpStream::connect(address).await.unwrap();
    let request = format!("GET {path} HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n");
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).await.unwrap();
    answer
}

/// A device that enters the room.
async fn device(address: &str) -> TcpStream {
    let mut stream = TcpStream::connect(address).await.unwrap();
    let request = format!(
        "GET /b/{ROOM} HTTP/1.1\r\nHost: x\r\nConnection: Upgrade\r\nUpgrade: tacita-call\r\n\r\n"
    );
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut answer = Vec::new();
    while !answer.ends_with(b"\r\n\r\n") {
        answer.push(stream.read_u8().await.unwrap());
    }
    assert!(answer.starts_with(b"HTTP/1.1 101 "));
    stream
}

async fn send(device: &mut TcpStream, packet: &[u8]) {
    device.write_u16(packet.len() as u16).await.unwrap();
    device.write_all(packet).await.unwrap();
}

async fn receive(device: &mut TcpStream) -> Vec<u8> {
    let mut packet = vec![0; device.read_u16().await.unwrap().into()];
    device.read_exact(&mut packet).await.unwrap();
    packet
}

async fn browser(address: &str) -> Socket {
    let url = format!("ws://{address}/browser/{ROOM}");
    tokio_tungstenite::connect_async(url).await.unwrap().0
}

async fn read(browser: &mut Socket) -> Vec<u8> {
    loop {
        match browser.next().await.unwrap().unwrap() {
            Message::Binary(packet) => return packet.to_vec(),
            Message::Ping(_) => {}
            other => panic!("{other:?}"),
        }
    }
}

#[tokio::test]
async fn the_page_is_served_with_its_limits() {
    let both = start(Limits::default()).await;
    let index = ask(&both.page, "/").await;
    assert!(index.starts_with("HTTP/1.1 200 ") && index.ends_with("<p>the page"));
    let headers = index.to_lowercase();
    for header in [
        "content-security-policy: default-src 'none'; script-src 'self' 'wasm-unsafe-eval';",
        "referrer-policy: no-referrer",
        "x-content-type-options: nosniff",
        "cache-control: no-cache",
    ] {
        assert!(headers.contains(header), "{header}");
    }
    let wasm = ask(&both.page, "/a.wasm").await;
    assert!(wasm.contains("application/wasm"));
    assert!(ask(&both.page, "/relay").await.ends_with(&"ab".repeat(32)));
    for missing in ["/nothing", "/../Cargo.toml", "/%2e%2e/Cargo.toml", "/q/1"] {
        let answer = ask(&both.page, missing).await;
        assert!(answer.starts_with("HTTP/1.1 4"), "{missing}");
        assert!(answer.to_lowercase().contains("content-security-policy"));
    }
    // And devices do not find it where they go.
    assert!(ask(&both.relay, "/").await.starts_with("HTTP/1.1 404 "));
}

#[tokio::test]
async fn a_browser_and_a_device_meet() {
    let both = start(Limits::default()).await;
    let mut page = browser(&both.page).await;
    let mut phone = device(&both.relay).await;
    let large = vec![7; 16 * 1024 + 17];
    send(&mut phone, &large).await;
    assert_eq!(read(&mut page).await, large);
    page.send(Message::binary(large.clone())).await.unwrap();
    assert_eq!(receive(&mut phone).await, large);

    // Whoever comes back takes the same place.
    let mut again = browser(&both.page).await;
    send(&mut phone, b"to the new one").await;
    assert_eq!(read(&mut again).await, b"to the new one");
    let end = timeout(Duration::from_secs(5), async {
        while let Some(Ok(message)) = page.next().await {
            assert!(!message.is_binary());
        }
    });
    end.await.expect("the old one is sent away");

    // Something that is not a packet ends it.
    again.send(Message::text("hello")).await.unwrap();
    let end = timeout(Duration::from_secs(5), again.next()).await.unwrap();
    assert!(!matches!(end, Some(Ok(Message::Binary(_)))));
}

#[tokio::test]
async fn nothing_is_lost_when_the_browser_is_slow() {
    let both = start(Limits::default()).await;
    let mut page = browser(&both.page).await;
    let mut phone = device(&both.relay).await;
    // More than what waits in the relay and in the network.
    const COUNT: usize = 150;
    let began = Instant::now();
    let writing = tokio::spawn(async move {
        for number in 0..COUNT {
            send(&mut phone, &vec![number as u8; 16 * 1024]).await;
        }
        phone
    });
    tokio::time::sleep(Duration::from_millis(500)).await;
    for number in 0..COUNT {
        assert_eq!(read(&mut page).await, vec![number as u8; 16 * 1024]);
    }
    writing.await.unwrap();
    // The first MiB leaves at once, and the rest at a MiB each second.
    let expected = Duration::from_secs_f64(COUNT as f64 / 64.0 - 1.0);
    assert!(began.elapsed() >= expected, "{:?}", began.elapsed());
}

#[tokio::test]
async fn browsers_have_limits_too() {
    let both = start(Limits {
        calls: 1,
        ..Limits::default()
    })
    .await;
    let page = browser(&both.page).await;
    let url = format!("ws://{}/browser/{ROOM}", both.page);
    assert!(tokio_tungstenite::connect_async(&url).await.is_err());
    drop(page);
    let again = async {
        while tokio_tungstenite::connect_async(&url).await.is_err() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    };
    timeout(Duration::from_secs(5), again).await.unwrap();
    assert!(
        ask(&both.page, "/browser/xyz")
            .await
            .starts_with("HTTP/1.1 4")
    );
}
