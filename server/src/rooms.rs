//! Where those who take part in a call meet, or a device and the browser that shows its
//! chats. See ADR 0028, 0031, 0033 and 0034.
//!
//! A room exists while at least one of them is in it, and only in memory. The relay passes
//! packets from each to all the others without knowing what they are, or when the call
//! starts and ends. Only a camera is different: it is seen by all, and they answer to it alone. It never keeps a packet for later: whoever is slow, or missing,
//! loses them. Only between a device and a browser nothing is lost while both are there:
//! whoever writes waits for whoever reads.
//!
//! Each packet is preceded by its length in two bytes.

use std::collections::HashMap;
use std::io;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::body::Bytes;
use axum::extract::ws::{Message, WebSocket};
use axum::http::StatusCode;
use futures_util::stream::{SplitSink, SplitStream};
use futures_util::{SinkExt as _, StreamExt as _};
use tokio::io::{AsyncRead, AsyncReadExt as _, AsyncWrite, AsyncWriteExt as _};
use tokio::sync::mpsc::{self, Receiver, Sender};
use tokio::time::{Instant, sleep, timeout};

use crate::lock;
use crate::store::Id;

/// What the connection speaks once it stops being HTTP.
pub const PROTOCOL: &str = "tacita-call";

/// Largest packet of a call, in bytes. Others end the connection.
const MAX_PACKET: usize = 1200;
/// The same for a browser: 16 KiB, and what encryption adds.
const MAX_BROWSER_PACKET: usize = 16 * 1024 + 64;
/// Tells whoever joins how many bytes it can send in a second.
pub const RATE: &str = "tacita-rate";
/// Whoever is silent for longer has gone.
const SILENCE: Duration = Duration::from_secs(30);
/// How long a packet can take to leave.
const SLOWNESS: Duration = Duration::from_secs(10);
/// More would fill the network for messages too.
const MAX_ROOMS: usize = 1000;
/// Bytes each can send in a second to a group, or to a camera: twice what a voice needs.
const GROUP_RATE: u32 = 16 * 1024;
/// Bytes a browser or its device can send in a second. A photo takes a moment.
const BROWSER_RATE: u32 = 1024 * 1024;
/// How often to ask a browser whether it is there. It answers by itself, also when it has
/// put the page to sleep.
const ASK: Duration = Duration::from_secs(10);

/// Who a room is for.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    Pair,
    Group,
    /// Whoever creates it shows something to all the others, and it ends when they leave.
    Camera,
    /// A device and a browser.
    Browser,
}

impl Kind {
    /// How many can be in it. A group has no more members.
    fn seats(self) -> usize {
        match self {
            Self::Pair | Self::Browser => 2,
            Self::Group | Self::Camera => 32,
        }
    }

    /// How many packets can wait for someone slow: about a second of pictures, or of the
    /// voices of a group.
    fn waiting(self) -> usize {
        match self {
            Self::Pair | Self::Camera => 150,
            Self::Group => 800,
            Self::Browser => 16,
        }
    }

    pub fn max_packet(self) -> usize {
        match self {
            Self::Pair | Self::Group | Self::Camera => MAX_PACKET,
            Self::Browser => MAX_BROWSER_PACKET,
        }
    }
}

/// Copies share the same rooms.
#[derive(Clone)]
pub struct Rooms {
    state: Arc<Mutex<State>>,
    /// Bytes each side of a call between two, or a camera, can send in a second.
    rate: u32,
}

#[derive(Default)]
struct State {
    rooms: HashMap<(Kind, Id), HashMap<Id, Place>>,
    /// Tells apart those who take the same place one after the other.
    joined: u64,
}

/// How to reach someone.
struct Place {
    number: u64,
    /// Whoever has created the room, or could have.
    first: bool,
    packets: Sender<Bytes>,
}

impl Rooms {
    pub fn new(rate: u32) -> Self {
        Self {
            state: Arc::default(),
            rate,
        }
    }

    /// How many bytes each can send in a second. In a group each is heard by many, so there
    /// is only room for the voice. Only whoever has asked for a camera receives it.
    fn rate(&self, kind: Kind, first: bool) -> u32 {
        match kind {
            Kind::Camera if first => self.rate,
            Kind::Pair => self.rate,
            Kind::Group | Kind::Camera => self.rate.min(GROUP_RATE),
            Kind::Browser => BROWSER_RATE,
        }
    }

    /// Takes a seat in a room, which must exist unless `create`. Whoever had that seat is
    /// sent away: it is the same device, whose old connection was lost.
    pub fn join(&self, kind: Kind, room: Id, seat: Id, create: bool) -> Result<Seat, StatusCode> {
        let mut state = lock(&self.state);
        match state.rooms.get(&(kind, room)) {
            None if !create => return Err(StatusCode::NOT_FOUND),
            None if state.rooms.len() >= MAX_ROOMS => return Err(StatusCode::TOO_MANY_REQUESTS),
            Some(places) if places.len() >= kind.seats() && !places.contains_key(&seat) => {
                return Err(StatusCode::TOO_MANY_REQUESTS);
            }
            // The camera of someone else, or its own.
            Some(places) if kind == Kind::Camera => {
                let first = places.iter().find(|(_, place)| place.first);
                if first.is_some_and(|(first, _)| (*first == seat) != create) {
                    return Err(StatusCode::CONFLICT);
                }
            }
            _ => {}
        }
        state.joined += 1;
        let number = state.joined;
        let (packets, arriving) = mpsc::channel(kind.waiting());
        let places = state.rooms.entry((kind, room)).or_default();
        let first = create;
        places.insert(
            seat,
            Place {
                number,
                first,
                packets,
            },
        );
        Ok(Seat {
            place: Taken {
                rooms: self.clone(),
                room: (kind, room),
                seat,
                number,
                first,
            },
            arriving,
        })
    }
}

/// A seat of someone, until dropped.
struct Taken {
    rooms: Rooms,
    room: (Kind, Id),
    seat: Id,
    number: u64,
    first: bool,
}

impl Taken {
    fn rate(&self) -> u32 {
        self.rooms.rate(self.room.0, self.first)
    }

    /// Gives a packet that has just arrived to the others.
    async fn pass_on(&self, packet: Bytes, allowance: &mut Allowance) {
        let delay = allowance.take(packet.len(), Instant::now());
        match self.room.0 {
            Kind::Pair | Kind::Group | Kind::Camera if delay.is_zero() => self.offer(&packet),
            Kind::Pair | Kind::Group | Kind::Camera => {}
            Kind::Browser => {
                if !delay.is_zero() {
                    sleep(delay).await;
                    allowance.take(packet.len(), Instant::now());
                }
                self.hand_over(packet).await;
            }
        }
    }

    /// Waits for the other to take it, if there.
    async fn hand_over(&self, packet: Bytes) {
        let other = {
            let state = lock(&self.rooms.state);
            let places = state.rooms.get(&self.room).into_iter().flatten();
            let mut others = places.filter(|(seat, _)| **seat != self.seat);
            others.next().map(|(_, place)| place.packets.clone())
        };
        if let Some(other) = other {
            // It may leave meanwhile.
            let _ = other.send(packet).await;
        }
    }

    /// Except those who are too slow.
    fn offer(&self, packet: &Bytes) {
        let state = lock(&self.rooms.state);
        for (seat, place) in state.rooms.get(&self.room).into_iter().flatten() {
            let audience = self.room.0 != Kind::Camera || self.first || place.first;
            if *seat != self.seat && audience {
                let _ = place.packets.try_send(packet.clone());
            }
        }
    }
}

impl Drop for Taken {
    fn drop(&mut self) {
        let mut state = lock(&self.rooms.state);
        let Some(places) = state.rooms.get_mut(&self.room) else {
            return;
        };
        // Unless someone else has it by now.
        if places
            .get(&self.seat)
            .is_some_and(|it| it.number == self.number)
        {
            places.remove(&self.seat);
            // There is nothing more to see. This sends away the others.
            if self.room.0 == Kind::Camera && self.first {
                places.clear();
            }
        }
        if places.is_empty() {
            state.rooms.remove(&self.room);
        }
    }
}

/// One of those in a call.
pub struct Seat {
    place: Taken,
    arriving: Receiver<Bytes>,
}

impl Seat {
    /// How many bytes it can send in a second.
    pub fn rate(&self) -> u32 {
        self.place.rate()
    }

    /// Passes packets both ways until the connection ends or its place is taken.
    pub async fn pass_on(self, connection: impl AsyncRead + AsyncWrite) {
        let Self { place, arriving } = self;
        let (reader, writer) = tokio::io::split(connection);
        tokio::select! {
            _ = read(reader, &place) => {}
            _ = write(writer, arriving) => {}
        }
    }

    /// The same for a browser, whose connections have packets already.
    pub async fn pass_on_page(self, connection: WebSocket) {
        let Self { place, arriving } = self;
        let (writer, reader) = connection.split();
        tokio::select! {
            _ = read_page(reader, &place) => {}
            _ = write_page(writer, arriving) => {}
        }
    }
}

/// Ends when the page does, or says something that is not a packet.
async fn read_page(mut reader: SplitStream<WebSocket>, place: &Taken) -> Option<()> {
    let mut allowance = Allowance::new(place.rate(), Instant::now());
    loop {
        match timeout(SILENCE, reader.next()).await.ok()??.ok()? {
            Message::Binary(packet) => place.pass_on(packet, &mut allowance).await,
            Message::Pong(_) | Message::Ping(_) => {}
            Message::Text(_) | Message::Close(_) => return None,
        }
    }
}

async fn write_page(
    mut writer: SplitSink<WebSocket, Message>,
    mut arriving: Receiver<Bytes>,
) -> Option<()> {
    loop {
        let message = match timeout(ASK, arriving.recv()).await {
            Ok(packet) => Message::Binary(packet?),
            Err(_) => Message::Ping(Bytes::new()),
        };
        timeout(SLOWNESS, writer.send(message)).await.ok()?.ok()?;
    }
}

async fn read(mut reader: impl AsyncRead + Unpin, place: &Taken) -> io::Result<()> {
    let mut allowance = Allowance::new(place.rate(), Instant::now());
    loop {
        let read = async {
            let length = usize::from(reader.read_u16().await?);
            if length > place.room.0.max_packet() {
                return Err(io::ErrorKind::InvalidData.into());
            }
            let mut packet = vec![0; length];
            reader.read_exact(&mut packet).await?;
            Ok::<_, io::Error>(packet)
        };
        let packet = timeout(SILENCE, read).await??;
        place.pass_on(packet.into(), &mut allowance).await;
    }
}

/// Ends when nobody can write here any more: the seat has been taken.
async fn write(
    mut writer: impl AsyncWrite + Unpin,
    mut arriving: Receiver<Bytes>,
) -> io::Result<()> {
    while let Some(packet) = arriving.recv().await {
        let length = u16::try_from(packet.len()).expect("checked on arrival");
        // Together, so that they leave in one record.
        let framed = [&length.to_be_bytes()[..], &packet].concat();
        timeout(SLOWNESS, async {
            writer.write_all(&framed).await?;
            writer.flush().await
        })
        .await??;
    }
    Ok(())
}

/// How much someone can still send now. It comes back evenly, up to a second's worth.
struct Allowance {
    rate: f64,
    left: f64,
    at: Instant,
}

impl Allowance {
    fn new(rate: u32, now: Instant) -> Self {
        Self {
            rate: rate.into(),
            left: rate.into(),
            at: now,
        }
    }

    /// Zero if so many bytes can go now, which then count. Otherwise how long to wait before
    /// trying again.
    fn take(&mut self, bytes: usize, now: Instant) -> Duration {
        let back = (now - self.at).as_secs_f64() * self.rate;
        self.left = (self.left + back).min(self.rate);
        self.at = now;
        let missing = bytes as f64 - self.left;
        if missing > 0.0 {
            return Duration::from_secs_f64(missing / self.rate);
        }
        self.left -= bytes as f64;
        Duration::ZERO
    }
}

#[cfg(test)]
mod tests {
    use tokio::io::{DuplexStream, duplex};

    use super::*;

    const ROOM: Id = [1; 16];
    const MAX_RATE: usize = 64 * 1024;

    fn rooms() -> Rooms {
        Rooms::new(MAX_RATE as u32)
    }

    /// Joins, and returns the other end of the connection.
    fn join(rooms: &Rooms, side: u8) -> Result<DuplexStream, StatusCode> {
        sit(rooms, Kind::Pair, side, side == 0)
    }

    fn sit(rooms: &Rooms, kind: Kind, seat: u8, new: bool) -> Result<DuplexStream, StatusCode> {
        let seat = rooms.join(kind, ROOM, [seat; 16], new)?;
        let (ours, theirs) = duplex(64 * 1024);
        tokio::spawn(seat.pass_on(theirs));
        Ok(ours)
    }

    async fn send(stream: &mut DuplexStream, packet: &[u8]) {
        stream.write_u16(packet.len() as u16).await.unwrap();
        stream.write_all(packet).await.unwrap();
    }

    async fn receive(stream: &mut DuplexStream) -> io::Result<Vec<u8>> {
        let mut packet = vec![0; stream.read_u16().await?.into()];
        stream.read_exact(&mut packet).await?;
        Ok(packet)
    }

    async fn gone(rooms: &Rooms) {
        while !lock(&rooms.state).rooms.is_empty() {
            sleep(Duration::from_millis(1)).await;
        }
    }

    #[tokio::test]
    async fn packets_go_to_the_other_side_only() {
        let rooms = rooms();
        assert_eq!(join(&rooms, 1).err(), Some(StatusCode::NOT_FOUND));
        let mut caller = join(&rooms, 0).unwrap();
        // Nobody is there: it is lost.
        send(&mut caller, b"early").await;
        sleep(Duration::from_millis(20)).await;
        let mut callee = join(&rooms, 1).unwrap();
        send(&mut caller, b"one").await;
        send(&mut callee, b"two").await;
        assert_eq!(receive(&mut callee).await.unwrap(), b"one");
        assert_eq!(receive(&mut caller).await.unwrap(), b"two");
        send(&mut caller, &[7; MAX_PACKET]).await;
        assert_eq!(receive(&mut callee).await.unwrap(), [7; MAX_PACKET]);

        // The last words of who leaves still arrive.
        send(&mut caller, b"bye").await;
        drop(caller);
        assert_eq!(receive(&mut callee).await.unwrap(), b"bye");
        drop(callee);
        gone(&rooms).await;
        assert_eq!(join(&rooms, 1).err(), Some(StatusCode::NOT_FOUND));
    }

    #[tokio::test]
    async fn a_new_connection_takes_the_place_of_the_old_one() {
        let rooms = rooms();
        let mut caller = join(&rooms, 0).unwrap();
        let mut old = join(&rooms, 1).unwrap();
        let mut new = join(&rooms, 1).unwrap();
        assert!(receive(&mut old).await.is_err(), "sent away");
        // The end of the old one must not free the place of the new one.
        sleep(Duration::from_millis(20)).await;
        send(&mut caller, b"hello").await;
        assert_eq!(receive(&mut new).await.unwrap(), b"hello");
        drop((caller, new));
        gone(&rooms).await;
    }

    #[tokio::test]
    async fn too_much_is_lost_and_too_large_ends_the_connection() {
        let rooms = rooms();
        let mut caller = join(&rooms, 0).unwrap();
        let mut callee = join(&rooms, 1).unwrap();
        for _ in 0..Kind::Pair.waiting() {
            send(&mut caller, &[0; MAX_PACKET]).await;
        }
        let mut arrived = 0;
        let wait = Duration::from_millis(100);
        while let Ok(Ok(packet)) = timeout(wait, receive(&mut callee)).await {
            arrived += packet.len();
        }
        assert!(arrived <= MAX_RATE + MAX_RATE / 4, "{arrived}");
        assert!(arrived > MAX_RATE - 2 * MAX_PACKET, "{arrived}");

        send(&mut caller, &[0; MAX_PACKET + 1]).await;
        assert!(receive(&mut caller).await.is_err());
        drop(callee);
        gone(&rooms).await;
    }

    #[tokio::test(start_paused = true)]
    async fn those_who_stay_silent_are_sent_away() {
        let rooms = rooms();
        let mut caller = join(&rooms, 0).unwrap();
        let start = Instant::now();
        assert!(receive(&mut caller).await.is_err());
        assert_eq!(start.elapsed().as_secs(), SILENCE.as_secs());
        gone(&rooms).await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_side_that_reads_nothing_does_not_stop_the_other() {
        let rooms = rooms();
        let mut caller = join(&rooms, 0).unwrap();
        let _callee = join(&rooms, 1).unwrap();
        for _ in 0..1000 {
            send(&mut caller, &[0; 500]).await;
            sleep(Duration::from_millis(20)).await;
        }
        // It was sent away for being slow.
        let state = lock(&rooms.state);
        let places: Vec<_> = state.rooms[&(Kind::Pair, ROOM)].keys().collect();
        assert_eq!(places, [&[0; 16]]);
    }

    #[test]
    fn there_is_a_limit_to_the_rooms() {
        let rooms = rooms();
        let id = |n: usize| (n as u128).to_be_bytes();
        let join = |room, seat| rooms.join(Kind::Pair, id(room), id(seat), true);
        let mut seats: Vec<_> = (0..MAX_ROOMS).map(|n| join(n, 0)).collect();
        let full = join(MAX_ROOMS, 0).err();
        assert_eq!(full, Some(StatusCode::TOO_MANY_REQUESTS));
        let second = join(0, 1);
        assert!(second.is_ok(), "no new room is needed");
        assert_eq!(join(0, 2).err(), Some(StatusCode::TOO_MANY_REQUESTS));
        assert!(join(0, 1).is_ok(), "it comes back");
        seats.pop();
        assert!(join(MAX_ROOMS, 0).is_ok());
    }

    #[tokio::test]
    async fn in_a_group_everyone_hears_all_the_others() {
        let rooms = rooms();
        let sit = |seat, new| sit(&rooms, Kind::Group, seat, new);
        assert_eq!(sit(0, false).err(), Some(StatusCode::NOT_FOUND));
        let mut first = sit(0, true).unwrap();
        let mut others = [1, 2].map(|seat| sit(seat, false).unwrap());
        send(&mut first, b"one").await;
        for other in &mut others {
            assert_eq!(receive(other).await.unwrap(), b"one");
        }
        send(&mut others[0], b"two").await;
        assert_eq!(receive(&mut first).await.unwrap(), b"two");
        assert_eq!(receive(&mut others[1]).await.unwrap(), b"two");
        // Whoever started it can leave.
        drop(first);
        send(&mut others[1], b"three").await;
        assert_eq!(receive(&mut others[0]).await.unwrap(), b"three");
        let more: Vec<_> = (3..33).map(|seat| sit(seat, false)).collect();
        assert!(more.iter().all(Result::is_ok));
        assert_eq!(sit(40, true).err(), Some(StatusCode::TOO_MANY_REQUESTS));
        drop((others, more));
        gone(&rooms).await;
        assert_eq!(rooms.rate(Kind::Group, true), GROUP_RATE);
        assert_eq!(Rooms::new(100).rate(Kind::Group, true), 100);
    }

    #[tokio::test]
    async fn a_camera_is_seen_by_all_and_hears_all() {
        let rooms = rooms();
        let sit = |seat, new| sit(&rooms, Kind::Camera, seat, new);
        assert_eq!(sit(1, false).err(), Some(StatusCode::NOT_FOUND));
        let mut camera = sit(0, true).unwrap();
        let mut others = [1, 2].map(|seat| sit(seat, false).unwrap());
        send(&mut others[0], b"I see").await;
        assert_eq!(receive(&mut camera).await.unwrap(), b"I see");
        send(&mut camera, b"picture").await;
        for other in &mut others {
            assert_eq!(receive(other).await.unwrap(), b"picture", "only this");
        }
        // Nobody takes the place of the camera, or becomes another one.
        assert_eq!(sit(3, true).err(), Some(StatusCode::CONFLICT));
        assert_eq!(sit(1, true).err(), Some(StatusCode::CONFLICT));
        assert_eq!(sit(0, false).err(), Some(StatusCode::CONFLICT));
        let mut again = sit(0, true).unwrap();
        assert!(receive(&mut camera).await.is_err(), "sent away");
        send(&mut again, b"back").await;
        assert_eq!(receive(&mut others[1]).await.unwrap(), b"back");
        drop(again);
        assert_eq!(receive(&mut others[0]).await.unwrap(), b"back");
        for other in &mut others {
            let end = timeout(Duration::from_secs(1), receive(other)).await;
            assert!(end.expect("at once").is_err(), "nothing to see");
        }
        gone(&rooms).await;
        assert_eq!(rooms.rate(Kind::Camera, true), MAX_RATE as u32);
        assert_eq!(rooms.rate(Kind::Camera, false), GROUP_RATE);
    }

    #[test]
    fn the_allowance_comes_back_with_time() {
        let start = Instant::now();
        let mut allowance = Allowance::new(MAX_RATE as u32, start);
        assert!(allowance.take(MAX_RATE, start).is_zero());
        assert!(!allowance.take(1, start).is_zero());
        let half = start + Duration::from_millis(500);
        let wait = allowance.take(MAX_RATE / 2 + 1, half);
        assert!((1..100).contains(&wait.as_micros()), "{wait:?}");
        assert!(allowance.take(MAX_RATE / 2, half).is_zero());
        let later = half + Duration::from_secs(60);
        assert!(!allowance.take(MAX_RATE + 1, later).is_zero());
    }
}
