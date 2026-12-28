//! Where the two sides of a call meet. See ADR 0028.
//!
//! A room exists while at least one side is in it, and only in memory. The relay passes
//! packets from one side to the other without knowing what they are, or when the call
//! starts and ends. It never keeps a packet for later: if a side is slow, or missing, it
//! loses them.
//!
//! Each packet is preceded by its length in two bytes.

use std::collections::HashMap;
use std::io;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::body::Bytes;
use axum::http::StatusCode;
use tokio::io::{AsyncRead, AsyncReadExt as _, AsyncWrite, AsyncWriteExt as _};
use tokio::sync::mpsc::{self, Receiver, Sender};
use tokio::time::{Instant, timeout};

use crate::lock;
use crate::store::Id;

/// What the connection speaks once it stops being HTTP.
pub const PROTOCOL: &str = "tacita-call";

/// Largest packet, in bytes. Others end the connection.
const MAX_PACKET: usize = 1200;
/// Tells whoever joins how many bytes it can send in a second.
pub const RATE: &str = "tacita-rate";
/// How many packets can wait for a slow side: a second of pictures.
const WAITING: usize = 150;
/// A side that is silent for longer has gone.
const SILENCE: Duration = Duration::from_secs(30);
/// How long a packet can take to leave.
const SLOWNESS: Duration = Duration::from_secs(10);
/// More would fill the network for messages too.
const MAX_ROOMS: usize = 1000;

/// Copies share the same rooms.
#[derive(Clone)]
pub struct Rooms {
    state: Arc<Mutex<State>>,
    /// Bytes each side can send in a second.
    pub rate: u32,
}

#[derive(Default)]
struct State {
    rooms: HashMap<Id, [Option<Place>; 2]>,
    /// Tells apart those who take the same place one after the other.
    joined: u64,
}

/// How to reach one side.
struct Place {
    number: u64,
    packets: Sender<Bytes>,
}

impl Rooms {
    pub fn new(rate: u32) -> Self {
        Self {
            state: Arc::default(),
            rate,
        }
    }

    /// Takes the place of `side` in a room. Whoever had it is sent away: it is the same
    /// device, whose old connection was lost.
    pub fn join(&self, room: Id, side: usize) -> Result<Seat, StatusCode> {
        let mut state = lock(&self.state);
        if !state.rooms.contains_key(&room) {
            if side != 0 {
                return Err(StatusCode::NOT_FOUND);
            }
            if state.rooms.len() >= MAX_ROOMS {
                return Err(StatusCode::TOO_MANY_REQUESTS);
            }
        }
        state.joined += 1;
        let number = state.joined;
        let (packets, arriving) = mpsc::channel(WAITING);
        let places = state.rooms.entry(room).or_default();
        places[side] = Some(Place { number, packets });
        Ok(Seat {
            place: Taken {
                rooms: self.clone(),
                room,
                side,
                number,
            },
            arriving,
        })
    }
}

/// The place of one side, until dropped.
struct Taken {
    rooms: Rooms,
    room: Id,
    side: usize,
    number: u64,
}

impl Taken {
    /// Gives a packet to the other side, if it is there and not too slow.
    fn pass_on(&self, packet: Bytes) {
        let state = lock(&self.rooms.state);
        let places = state.rooms.get(&self.room);
        if let Some(other) = places.and_then(|places| places[1 - self.side].as_ref()) {
            let _ = other.packets.try_send(packet);
        }
    }
}

impl Drop for Taken {
    fn drop(&mut self) {
        let mut state = lock(&self.rooms.state);
        let Some(places) = state.rooms.get_mut(&self.room) else {
            return;
        };
        let place = &mut places[self.side];
        // Unless someone else has it by now.
        if place.as_ref().is_some_and(|it| it.number == self.number) {
            *place = None;
        }
        if places.iter().all(Option::is_none) {
            state.rooms.remove(&self.room);
        }
    }
}

/// One side of a call.
pub struct Seat {
    place: Taken,
    arriving: Receiver<Bytes>,
}

impl Seat {
    /// Passes packets both ways until the connection ends or its place is taken.
    pub async fn pass_on(self, connection: impl AsyncRead + AsyncWrite) {
        let Self { place, arriving } = self;
        let (reader, writer) = tokio::io::split(connection);
        tokio::select! {
            _ = read(reader, &place) => {}
            _ = write(writer, arriving) => {}
        }
    }
}

async fn read(mut reader: impl AsyncRead + Unpin, place: &Taken) -> io::Result<()> {
    let mut allowance = Allowance::new(place.rooms.rate, Instant::now());
    loop {
        let read = async {
            let length = usize::from(reader.read_u16().await?);
            if length > MAX_PACKET {
                return Err(io::ErrorKind::InvalidData.into());
            }
            let mut packet = vec![0; length];
            reader.read_exact(&mut packet).await?;
            Ok::<_, io::Error>(packet)
        };
        let packet = timeout(SILENCE, read).await??;
        if allowance.take(packet.len(), Instant::now()) {
            place.pass_on(packet.into());
        }
    }
}

/// Ends when nobody can write to this side any more: its place has been taken.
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

/// How much one side can still send now. It comes back evenly, up to a second's worth.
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

    fn take(&mut self, bytes: usize, now: Instant) -> bool {
        let back = (now - self.at).as_secs_f64() * self.rate;
        self.left = (self.left + back).min(self.rate);
        self.at = now;
        let allowed = self.left >= bytes as f64;
        if allowed {
            self.left -= bytes as f64;
        }
        allowed
    }
}

#[cfg(test)]
mod tests {
    use tokio::io::{DuplexStream, duplex};
    use tokio::time::sleep;

    use super::*;

    const ROOM: Id = [1; 16];
    const MAX_RATE: usize = 64 * 1024;

    fn rooms() -> Rooms {
        Rooms::new(MAX_RATE as u32)
    }

    /// Joins, and returns the other end of the connection.
    fn join(rooms: &Rooms, side: usize) -> Result<DuplexStream, StatusCode> {
        let seat = rooms.join(ROOM, side)?;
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
        for _ in 0..WAITING {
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
        let places = |state: &State| state.rooms[&ROOM].each_ref().map(Option::is_some);
        assert_eq!(places(&lock(&rooms.state)), [true, false]);
    }

    #[test]
    fn there_is_a_limit_to_the_rooms() {
        let rooms = rooms();
        let id = |n: usize| (n as u128).to_be_bytes();
        let mut seats: Vec<_> = (0..MAX_ROOMS).map(|n| rooms.join(id(n), 0)).collect();
        let full = rooms.join(id(MAX_ROOMS), 0).err();
        assert_eq!(full, Some(StatusCode::TOO_MANY_REQUESTS));
        assert!(rooms.join(id(0), 1).is_ok(), "no new room is needed");
        seats.pop();
        assert!(rooms.join(id(MAX_ROOMS), 0).is_ok());
    }

    #[test]
    fn the_allowance_comes_back_with_time() {
        let start = Instant::now();
        let mut allowance = Allowance::new(MAX_RATE as u32, start);
        assert!(allowance.take(MAX_RATE, start));
        assert!(!allowance.take(1, start));
        let half = start + Duration::from_millis(500);
        assert!(!allowance.take(MAX_RATE / 2 + 1, half));
        assert!(allowance.take(MAX_RATE / 2, half));
        let later = half + Duration::from_secs(60);
        assert!(!allowance.take(MAX_RATE + 1, later));
    }
}
