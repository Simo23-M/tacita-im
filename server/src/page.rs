//! What a browser needs to show the chats of a device: the files of the page, and a
//! WebSocket into the room where the device waits. See ADR 0033.
//!
//! Browsers accept only certificates of the authorities they know, so this is a listener of
//! its own, without encryption, for a web server that has such a certificate and passes on
//! the requests.

use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;

use axum::Router;
use axum::extract::ws::WebSocketUpgrade;
use axum::extract::{ConnectInfo, Path, Request, State};
use axum::http::{HeaderMap, HeaderName, HeaderValue, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::Response;
use axum::routing::get;
use tower_http::services::ServeDir;
use tower_http::set_header::SetResponseHeaderLayer;

use crate::limits::Clients;
use crate::rooms::Kind;
use crate::store::Id;
use crate::{Peer, Relay, parse_id};

/// The seats of the two.
pub(crate) const DEVICE: Id = [1; 16];
const BROWSER: Id = [0; 16];

/// What the page may do: run its own code, talk to this relay, and nothing else. Code that
/// somebody managed to add could not send anything elsewhere.
const POLICY: &str = "default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; \
    style-src 'self' 'unsafe-inline'; img-src 'self' blob: data:; font-src 'self'; \
    connect-src 'self'; media-src blob:; manifest-src 'self'; base-uri 'self'; \
    form-action 'none'; frame-ancestors 'none'";

pub struct Page {
    /// Where its files are.
    pub files: PathBuf,
    /// The relay's public key, which devices compare with those they know.
    pub relay: [u8; 32],
}

pub(crate) fn routes(relay: Relay, page: &Page) -> Router {
    let key: String = page
        .relay
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let mut router = Router::new()
        .route("/relay", get(move || async { key }))
        .route("/browser/{room}", get(enter))
        .fallback_service(ServeDir::new(&page.files));
    for (name, value) in [
        (header::CONTENT_SECURITY_POLICY, POLICY),
        (header::REFERRER_POLICY, "no-referrer"),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (
            HeaderName::from_static("cross-origin-opener-policy"),
            "same-origin",
        ),
        // A page of yesterday may not understand the device of today.
        (header::CACHE_CONTROL, "no-cache"),
    ] {
        let value = HeaderValue::from_static(value);
        router = router.layer(SetResponseHeaderLayer::overriding(name, value));
    }
    let clients = relay.clients.clone();
    router
        .layer(middleware::from_fn_with_state(clients, limit))
        .with_state(relay)
}

async fn limit(
    State(clients): State<Clients>,
    ConnectInfo(Peer(client)): ConnectInfo<Peer>,
    request: Request,
    next: Next,
) -> Result<Response, StatusCode> {
    if !clients.may_request(who(client, request.headers())) {
        return Err(StatusCode::TOO_MANY_REQUESTS);
    }
    Ok(next.run(request).await)
}

/// The address of the browser. The web server in between adds it at the end, after whatever
/// the browser itself may have invented.
fn who(client: SocketAddr, headers: &HeaderMap) -> IpAddr {
    let near = match client.ip().to_canonical() {
        IpAddr::V4(ip) => ip.is_loopback() || ip.is_private(),
        IpAddr::V6(ip) => ip.is_loopback() || ip.is_unique_local(),
    };
    let told = headers.get_all("x-forwarded-for").iter().next_back();
    told.filter(|_| near)
        .and_then(|list| list.to_str().ok()?.rsplit(',').next()?.trim().parse().ok())
        .unwrap_or(client.ip())
}

/// Puts a browser in the room of its device. Either can come first.
async fn enter(
    State(relay): State<Relay>,
    ConnectInfo(Peer(client)): ConnectInfo<Peer>,
    Path(room): Path<String>,
    headers: HeaderMap,
    upgrade: WebSocketUpgrade,
) -> Result<Response, StatusCode> {
    let room = parse_id(&room)?;
    let open = relay.clients.join_call(who(client, &headers));
    let open = open.ok_or(StatusCode::TOO_MANY_REQUESTS)?;
    let seat = relay.rooms.join(Kind::Browser, room, BROWSER, true)?;
    let most = Kind::Browser.max_packet();
    Ok(upgrade
        .max_message_size(most)
        .max_frame_size(most)
        .on_upgrade(async move |connection| {
            let _open = open;
            seat.pass_on_page(connection).await;
        }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_web_server_nearby_is_believed() {
        let ask = |client: &str, told: &[&'static str]| {
            let mut headers = HeaderMap::new();
            for value in told {
                headers.append("x-forwarded-for", HeaderValue::from_static(value));
            }
            who(client.parse().unwrap(), &headers).to_string()
        };
        assert_eq!(ask("127.0.0.1:1", &["203.0.113.5"]), "203.0.113.5");
        assert_eq!(ask("[::1]:1", &["1.1.1.1, 2001:db8::1"]), "2001:db8::1");
        assert_eq!(ask("172.17.0.1:1", &["1.1.1.1", "2.2.2.2"]), "2.2.2.2");
        assert_eq!(ask("203.0.113.9:1", &["1.1.1.1"]), "203.0.113.9");
        assert_eq!(ask("127.0.0.1:1", &[]), "127.0.0.1");
        assert_eq!(ask("127.0.0.1:1", &["nobody"]), "127.0.0.1");
    }
}
