//! A store-and-forward relay for opaque envelopes. See ADR 0008, ADR 0012 and, for
//! the encryption of connections, [`tls`]. It also keeps slots that can be written
//! only once, which let the members of a group agree on an order (ADR 0022), and parts
//! of files (ADR 0024), passes on the packets of calls (ADR 0028), and knows who holds a
//! name (ADR 0040), without knowing the name. It can also serve
//! the [`page`] that shows the chats of a device in a browser (ADR 0033).
//!
//! It never opens a payload, and must never log IP addresses, queue ids or keys.

pub mod files;
pub mod limits;
pub mod page;
mod rooms;
pub mod store;
pub mod tls;

use std::collections::HashMap;
use std::fmt;
use std::io;
use std::net::SocketAddr;
use std::pin::pin;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use axum::Router;
use axum::body::Bytes;
use axum::extract::connect_info::Connected;
use axum::extract::{ConnectInfo, DefaultBodyLimit, Path, Query, Request, State};
use axum::http::{HeaderMap, HeaderName, HeaderValue, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::serve::{IncomingStream, Listener};
use hyper_util::rt::TokioIo;
use tokio::net::TcpListener;
use tokio::sync::Notify;

use files::Files;
use limits::Clients;
use rooms::{Kind, Rooms, Seat};
use store::{Error, Id, Store, today};

pub const MAX_PAYLOAD: usize = 64 * 1024;
/// Half a MiB, and what encryption adds.
pub const MAX_PART: usize = 512 * 1024 + 64;
/// What a name leads to. It never needs more.
pub const MAX_NAME: usize = 1024;
/// With which key a name will be held from now on, if not with the same.
const NEXT_KEY: &str = "next-key";
/// Long, so that a phone can sleep between two requests. Connections that stay silent
/// for longer are often cut by routers and mobile networks.
const MAX_WAIT: Duration = Duration::from_secs(5 * 60);

#[derive(Clone)]
struct Relay {
    store: Arc<Mutex<Store>>,
    files: Arc<Mutex<Files>>,
    waiting: Waiting,
    rooms: Rooms,
    clients: Clients,
}

impl Relay {
    fn new(store: Store, files: Files, clients: Clients) -> Self {
        Self {
            store: Arc::new(Mutex::new(store)),
            files: Arc::new(Mutex::new(files)),
            waiting: Waiting::default(),
            rooms: Rooms::new(clients.limits().call_rate),
            clients,
        }
    }

    async fn store<T: Send + 'static>(
        &self,
        work: impl FnOnce(&mut Store) -> Result<T, Error> + Send + 'static,
    ) -> Result<T, StatusCode> {
        run(&self.store, work).await
    }

    async fn files<T: Send + 'static>(
        &self,
        work: impl FnOnce(&mut Files) -> Result<T, Error> + Send + 'static,
    ) -> Result<T, StatusCode> {
        run(&self.files, work).await
    }
}

/// Runs `work` where waiting for the disk does not hold up other requests.
async fn run<D: Send + 'static, T: Send + 'static>(
    database: &Arc<Mutex<D>>,
    work: impl FnOnce(&mut D) -> Result<T, Error> + Send + 'static,
) -> Result<T, StatusCode> {
    let database = database.clone();
    let task = tokio::task::spawn_blocking(move || work(&mut lock(&database)));
    let result = task.await.map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    result.map_err(|error| match error {
        Error::NotFound => StatusCode::NOT_FOUND,
        Error::Taken => StatusCode::CONFLICT,
        Error::NotAllowed => StatusCode::TOO_MANY_REQUESTS,
        Error::Full => StatusCode::INSUFFICIENT_STORAGE,
        Error::Database(error) => {
            // Only the kind of failure: no ids, keys or addresses.
            eprintln!("database error: {:?}", error.sqlite_error());
            StatusCode::INTERNAL_SERVER_ERROR
        }
    })
}

/// The queues whose owners are waiting for an envelope right now.
#[derive(Clone, Default)]
struct Waiting(Arc<Mutex<HashMap<Id, Arc<Notify>>>>);

impl Waiting {
    fn join(&self, queue: Id) -> Waiter {
        let arrived = lock(&self.0).entry(queue).or_default().clone();
        Waiter {
            waiting: self.clone(),
            queue,
            arrived,
        }
    }

    fn wake(&self, queue: &Id) {
        if let Some(arrived) = lock(&self.0).get(queue) {
            // All of them: one may be a connection that the client has lost.
            arrived.notify_waiters();
        }
    }
}

struct Waiter {
    waiting: Waiting,
    queue: Id,
    arrived: Arc<Notify>,
}

/// Also runs when the client disconnects while waiting.
impl Drop for Waiter {
    fn drop(&mut self) {
        let mut waiting = lock(&self.waiting.0);
        // One reference is ours and one is in the map: nobody else is waiting.
        if Arc::strong_count(&self.arrived) == 2 {
            waiting.remove(&self.queue);
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Who is at the other end of a connection.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Peer(pub SocketAddr);

impl Connected<IncomingStream<'_, tls::TlsListener>> for Peer {
    fn connect_info(stream: IncomingStream<'_, tls::TlsListener>) -> Self {
        Self(*stream.remote_addr())
    }
}

/// Without encryption, for tests.
impl Connected<IncomingStream<'_, TcpListener>> for Peer {
    fn connect_info(stream: IncomingStream<'_, TcpListener>) -> Self {
        Self(*stream.remote_addr())
    }
}

/// Runs the relay made by [`app`]. Use a [`tls::TlsListener`]: requests carry queue
/// ids and read keys.
pub async fn serve<L>(listener: L, app: Router) -> io::Result<()>
where
    L: Listener,
    L::Addr: fmt::Debug,
    Peer: for<'a> Connected<IncomingStream<'a, L>>,
{
    axum::serve(listener, app.into_make_service_with_connect_info::<Peer>()).await
}

/// The relay's behaviour. Works only through [`serve`], which tells it who is asking.
pub fn app(store: Store, files: Files, clients: Clients) -> Router {
    routes(Relay::new(store, files, clients))
}

/// The same, and what [`page`] serves to browsers, on another address.
pub fn app_with_page(
    store: Store,
    files: Files,
    clients: Clients,
    page: &page::Page,
) -> (Router, Router) {
    let relay = Relay::new(store, files, clients);
    (routes(relay.clone()), page::routes(relay, page))
}

fn routes(relay: Relay) -> Router {
    let part = get(read_part).put(add_part).delete(erase_part);
    let name = get(find_name).put(take_name).delete(leave_name);
    Router::new()
        .route("/q/{queue}", get(fetch).put(create).delete(remove))
        .route("/q/{queue}/{envelope}", post(deliver))
        .route("/q/{queue}/{envelope}", delete(confirm))
        .route("/s/{slot}", get(read_slot).put(claim))
        .route("/c/{room}/{side}", get(join_call))
        .route(
            "/g/{room}/{seat}",
            get(join_group_call).put(start_group_call),
        )
        .route("/v/{room}/{seat}", get(watch_camera).put(open_camera))
        .route("/b/{room}", get(show_chats))
        .layer(DefaultBodyLimit::max(MAX_PAYLOAD))
        .route("/n/{name}", name.layer(DefaultBodyLimit::max(MAX_NAME)))
        .route("/f/{part}", part.layer(DefaultBodyLimit::max(MAX_PART)))
        .layer(middleware::from_fn_with_state(relay.clients.clone(), limit))
        .with_state(relay)
}

/// Turns away clients that ask too often, before doing any work for them.
async fn limit(
    State(clients): State<Clients>,
    ConnectInfo(Peer(client)): ConnectInfo<Peer>,
    request: Request,
    next: Next,
) -> Result<Response, StatusCode> {
    if !clients.may_request(client.ip()) {
        return Err(StatusCode::TOO_MANY_REQUESTS);
    }
    Ok(next.run(request).await)
}

/// Creates a queue. Repeating the call with the same key is harmless.
async fn create(
    State(relay): State<Relay>,
    ConnectInfo(Peer(client)): ConnectInfo<Peer>,
    Path(queue): Path<String>,
    headers: HeaderMap,
) -> Result<StatusCode, StatusCode> {
    let (queue, key) = (parse_id(&queue)?, read_key(&headers)?);
    let clients = relay.clients.clone();
    let allowed = move || clients.may_create_queue(client.ip());
    let work = move |store: &mut Store| store.create(&queue, &key, today(), allowed);
    let created = relay.store(work).await?;
    Ok(if created {
        StatusCode::CREATED
    } else {
        StatusCode::OK
    })
}

/// Stores an envelope. Repeating it while it is still queued has no effect.
async fn deliver(
    State(relay): State<Relay>,
    ConnectInfo(Peer(client)): ConnectInfo<Peer>,
    Path((queue, envelope)): Path<(String, String)>,
    payload: Bytes,
) -> Result<StatusCode, StatusCode> {
    let (queue, envelope) = (parse_id(&queue)?, parse_id(&envelope)?);
    let (clients, size) = (relay.clients.clone(), payload.len());
    let allowed = move || clients.may_store(client.ip(), size);
    let work =
        move |store: &mut Store| store.deliver(&queue, &envelope, &payload, today(), allowed);
    relay.store(work).await?;
    relay.waiting.wake(&queue);
    Ok(StatusCode::ACCEPTED)
}

#[derive(serde::Deserialize)]
struct Wait {
    /// How many seconds to wait for an envelope if there is none.
    #[serde(default)]
    wait: u64,
}

/// Returns the oldest envelope without removing it, or 204 if there is none.
async fn fetch(
    State(relay): State<Relay>,
    Path(queue): Path<String>,
    Query(Wait { wait }): Query<Wait>,
    headers: HeaderMap,
) -> Result<Response, StatusCode> {
    let (queue, key) = (parse_id(&queue)?, read_key(&headers)?);
    let deadline = tokio::time::Instant::now() + Duration::from_secs(wait).min(MAX_WAIT);
    let waiter = relay.waiting.join(queue);
    loop {
        // Before looking, so that an arrival in between is not missed.
        let mut arrived = pin!(waiter.arrived.notified());
        arrived.as_mut().enable();
        let work = move |store: &mut Store| store.oldest(&queue, &key, today());
        if let Some((envelope, payload)) = relay.store(work).await? {
            let name = HeaderName::from_static("envelope-id");
            return Ok(([(name, hex(&envelope))], payload).into_response());
        }
        if tokio::time::timeout_at(deadline, arrived).await.is_err() {
            return Ok(StatusCode::NO_CONTENT.into_response());
        }
    }
}

/// Deletes an envelope that its recipient has processed.
async fn confirm(
    State(relay): State<Relay>,
    Path((queue, envelope)): Path<(String, String)>,
    headers: HeaderMap,
) -> Result<StatusCode, StatusCode> {
    let (queue, envelope) = (parse_id(&queue)?, parse_id(&envelope)?);
    let key = read_key(&headers)?;
    let work = move |store: &mut Store| store.confirm(&queue, &key, &envelope, today());
    relay.store(work).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Deletes a queue that its owner no longer needs.
async fn remove(
    State(relay): State<Relay>,
    Path(queue): Path<String>,
    headers: HeaderMap,
) -> Result<StatusCode, StatusCode> {
    let (queue, key) = (parse_id(&queue)?, read_key(&headers)?);
    let work = move |store: &mut Store| store.delete(&queue, &key, today());
    relay.store(work).await?;
    // Whoever is waiting on it looks again and finds nothing.
    relay.waiting.wake(&queue);
    Ok(StatusCode::NO_CONTENT)
}

/// Writes a slot. If it was already written, answers 409 with what it holds. Repeating
/// the call is harmless.
async fn claim(
    State(relay): State<Relay>,
    ConnectInfo(Peer(client)): ConnectInfo<Peer>,
    Path(slot): Path<String>,
    payload: Bytes,
) -> Result<Response, StatusCode> {
    let slot = parse_id(&slot)?;
    let (clients, size) = (relay.clients.clone(), payload.len());
    let allowed = move || clients.may_store(client.ip(), size);
    let mine = payload.clone();
    let work = move |store: &mut Store| store.claim(&slot, &payload, today(), allowed);
    Ok(match relay.store(work).await? {
        None => StatusCode::CREATED.into_response(),
        Some(held) if held == mine => StatusCode::OK.into_response(),
        Some(held) => (StatusCode::CONFLICT, held).into_response(),
    })
}

async fn read_slot(
    State(relay): State<Relay>,
    Path(slot): Path<String>,
) -> Result<Vec<u8>, StatusCode> {
    let slot = parse_id(&slot)?;
    let held = relay.store(move |store| store.slot(&slot, today())).await?;
    held.ok_or(StatusCode::NOT_FOUND)
}

/// Stores a part of a file. The key allows erasing it. Repeating the call is harmless.
async fn add_part(
    State(relay): State<Relay>,
    ConnectInfo(Peer(client)): ConnectInfo<Peer>,
    Path(part): Path<String>,
    headers: HeaderMap,
    payload: Bytes,
) -> Result<StatusCode, StatusCode> {
    let (part, key) = (parse_id(&part)?, read_key(&headers)?);
    let (clients, size) = (relay.clients.clone(), payload.len());
    let allowed = move || clients.may_store_file(client.ip(), size);
    let work = move |files: &mut Files| files.add(&part, &key, &payload, today(), allowed);
    Ok(match relay.files(work).await? {
        true => StatusCode::CREATED,
        false => StatusCode::OK,
    })
}

async fn read_part(
    State(relay): State<Relay>,
    Path(part): Path<String>,
) -> Result<Vec<u8>, StatusCode> {
    let part = parse_id(&part)?;
    relay.files(move |files| files.read(&part, today())).await
}

async fn erase_part(
    State(relay): State<Relay>,
    Path(part): Path<String>,
    headers: HeaderMap,
) -> Result<StatusCode, StatusCode> {
    let (part, key) = (parse_id(&part)?, read_key(&headers)?);
    relay.files(move |files| files.erase(&part, &key)).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Takes a name, unless someone else holds it, or says again where it leads. Repeating the
/// call is harmless.
async fn take_name(
    State(relay): State<Relay>,
    ConnectInfo(Peer(client)): ConnectInfo<Peer>,
    Path(name): Path<String>,
    headers: HeaderMap,
    payload: Bytes,
) -> Result<StatusCode, StatusCode> {
    let (name, key) = (parse_id(&name)?, read_key(&headers)?);
    let next = match headers.get(NEXT_KEY) {
        Some(next) => parse_id(next.to_str().map_err(|_| StatusCode::BAD_REQUEST)?)?,
        None => key,
    };
    let clients = relay.clients.clone();
    let allowed = move || clients.may_take_name(client.ip());
    let work =
        move |store: &mut Store| store.take_name(&name, (&key, &next), &payload, today(), allowed);
    Ok(match relay.store(work).await? {
        true => StatusCode::CREATED,
        false => StatusCode::OK,
    })
}

async fn find_name(
    State(relay): State<Relay>,
    ConnectInfo(Peer(client)): ConnectInfo<Peer>,
    Path(name): Path<String>,
) -> Result<Vec<u8>, StatusCode> {
    let name = parse_id(&name)?;
    if !relay.clients.may_search(client.ip()) {
        return Err(StatusCode::TOO_MANY_REQUESTS);
    }
    let found = relay.store(move |store| store.name(&name, today())).await?;
    found.ok_or(StatusCode::NOT_FOUND)
}

async fn leave_name(
    State(relay): State<Relay>,
    Path(name): Path<String>,
    headers: HeaderMap,
) -> Result<StatusCode, StatusCode> {
    let (name, key) = (parse_id(&name)?, read_key(&headers)?);
    let work = move |store: &mut Store| store.leave_name(&name, &key, today());
    relay.store(work).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Enters a call between two. Side 0 creates the room, and side 1 enters only if someone
/// is there.
async fn join_call(
    State(relay): State<Relay>,
    ConnectInfo(Peer(client)): ConnectInfo<Peer>,
    Path((room, side)): Path<(String, String)>,
    request: Request,
) -> Result<Response, StatusCode> {
    let side = match side.as_str() {
        "0" => 0,
        "1" => 1,
        _ => return Err(StatusCode::BAD_REQUEST),
    };
    let sit = |rooms: &Rooms, room| rooms.join(Kind::Pair, room, [side; 16], side == 0);
    enter(&relay, client, &room, request, sit)
}

/// Enters a call of a group, if someone is there. Each chooses a seat at random, and keeps
/// it if the connection is lost.
async fn join_group_call(
    State(relay): State<Relay>,
    ConnectInfo(Peer(client)): ConnectInfo<Peer>,
    Path((room, seat)): Path<(String, String)>,
    request: Request,
) -> Result<Response, StatusCode> {
    enter_as(&relay, client, (&room, &seat), request, Kind::Group, false)
}

/// The same, and creates the room if it does not exist.
async fn start_group_call(
    State(relay): State<Relay>,
    ConnectInfo(Peer(client)): ConnectInfo<Peer>,
    Path((room, seat)): Path<(String, String)>,
    request: Request,
) -> Result<Response, StatusCode> {
    enter_as(&relay, client, (&room, &seat), request, Kind::Group, true)
}

/// Goes to see what a camera shows, if it is on.
async fn watch_camera(
    State(relay): State<Relay>,
    ConnectInfo(Peer(client)): ConnectInfo<Peer>,
    Path((room, seat)): Path<(String, String)>,
    request: Request,
) -> Result<Response, StatusCode> {
    enter_as(&relay, client, (&room, &seat), request, Kind::Camera, false)
}

/// Shows what a camera sees to those who come.
async fn open_camera(
    State(relay): State<Relay>,
    ConnectInfo(Peer(client)): ConnectInfo<Peer>,
    Path((room, seat)): Path<(String, String)>,
    request: Request,
) -> Result<Response, StatusCode> {
    enter_as(&relay, client, (&room, &seat), request, Kind::Camera, true)
}

fn enter_as(
    relay: &Relay,
    client: SocketAddr,
    (room, seat): (&str, &str),
    request: Request,
    kind: Kind,
    create: bool,
) -> Result<Response, StatusCode> {
    let seat = parse_id(seat)?;
    let sit = |rooms: &Rooms, room| rooms.join(kind, room, seat, create);
    enter(relay, client, room, request, sit)
}

/// Puts the device whose chats a browser shows in their room. Either can come first.
async fn show_chats(
    State(relay): State<Relay>,
    ConnectInfo(Peer(client)): ConnectInfo<Peer>,
    Path(room): Path<String>,
    request: Request,
) -> Result<Response, StatusCode> {
    let sit = |rooms: &Rooms, room| rooms.join(Kind::Browser, room, page::DEVICE, true);
    enter(&relay, client, &room, request, sit)
}

/// Turns the connection into a seat of a room: see [`rooms`].
fn enter(
    relay: &Relay,
    client: SocketAddr,
    room: &str,
    mut request: Request,
    sit: impl FnOnce(&Rooms, Id) -> Result<Seat, StatusCode>,
) -> Result<Response, StatusCode> {
    let room = parse_id(room)?;
    let wanted = request.headers().get(header::UPGRADE);
    if wanted.is_none_or(|protocol| protocol != rooms::PROTOCOL) {
        return Err(StatusCode::UPGRADE_REQUIRED);
    }
    let connection = request
        .extensions_mut()
        .remove::<hyper::upgrade::OnUpgrade>()
        .ok_or(StatusCode::UPGRADE_REQUIRED)?;
    let open = relay.clients.join_call(client.ip());
    let open = open.ok_or(StatusCode::TOO_MANY_REQUESTS)?;
    let seat = sit(&relay.rooms, room)?;
    let rate = seat.rate();
    tokio::spawn(async move {
        let _open = open;
        if let Ok(connection) = connection.await {
            seat.pass_on(TokioIo::new(connection)).await;
        }
    });
    let headers = [
        (header::CONNECTION, HeaderValue::from_static("upgrade")),
        (header::UPGRADE, HeaderValue::from_static(rooms::PROTOCOL)),
        (HeaderName::from_static(rooms::RATE), rate.into()),
    ];
    Ok((StatusCode::SWITCHING_PROTOCOLS, headers).into_response())
}

fn read_key(headers: &HeaderMap) -> Result<Id, StatusCode> {
    headers
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok()?.strip_prefix("Bearer "))
        .and_then(|key| parse_id(key).ok())
        .ok_or(StatusCode::UNAUTHORIZED)
}

fn parse_id(text: &str) -> Result<Id, StatusCode> {
    let valid = text.len() == 32 && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
    if !valid {
        return Err(StatusCode::BAD_REQUEST);
    }
    u128::from_str_radix(text, 16)
        .map(u128::to_be_bytes)
        .map_err(|_| StatusCode::BAD_REQUEST)
}

fn hex(id: &Id) -> String {
    format!("{:032x}", u128::from_be_bytes(*id))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_is_kept_about_those_who_stopped_waiting() {
        let waiting = Waiting::default();
        let (first, second) = (waiting.join([1; 16]), waiting.join([1; 16]));
        drop(first);
        assert_eq!(lock(&waiting.0).len(), 1);
        drop(second);
        assert!(lock(&waiting.0).is_empty());
    }
}
