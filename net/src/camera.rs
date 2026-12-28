//! The cameras of those who are in the call of a group. See ADR 0034.
//!
//! Each camera has a room of its own on the relay: [`Filming`] is whoever has opened it, and
//! [`Watching`] one of those who go there to see. [`Attention`] decides how many this
//! device can watch. They belong to the thread of the call: see [`crate::group_call`].

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tacita_core::address::RelayAddress;
use tacita_core::call::RoomId;
use tacita_core::group_call::{GroupCipher, GroupKey, Opened, Tag};

use crate::line::{self, Place};
use crate::link::{self, Happened, Line, lock};
use crate::relay::Error;
use crate::video::{self, Assembler, Pace, Picture};

/// How many cameras can be on in a call. More would be too small to see, and too much for
/// phones and relays.
pub const MOST: usize = 6;

/// Between two attempts to join.
const RETRY: Duration = Duration::from_secs(1);
/// How often to say that one is there, or that something is missing.
const REPEAT: Duration = Duration::from_secs(1);
/// The same if everything is fine.
const STAY: Duration = Duration::from_secs(4);
/// Whoever is silent for longer has gone, or the line is dead.
const GONE_AFTER: Duration = Duration::from_secs(10);

/// The first byte of a packet. This one introduces its sender.
const HERE: u8 = 0;
/// Followed by when it left, in milliseconds, and by a piece of a picture: see
/// [`video::split`].
const SHOWS: u8 = 1;
/// Followed by the number of the last picture that arrived, and by [`WANTS_KEY`] or zero.
const SEES: u8 = 2;

const WANTS_KEY: u8 = 1;

/// Milliseconds since `start`. They begin again after 49 days.
fn clock(start: Instant, now: Instant) -> u32 {
    (now - start).as_millis() as u32
}

/// Tells apart the places of this device. Not the room, which others choose.
pub type SeatId = [u8; 16];

/// A place in the room of a camera, kept while the network comes and goes.
struct Seat {
    relay: RelayAddress,
    room: RoomId,
    seat: SeatId,
    /// Whether the camera is of this device.
    ours: bool,
    cipher: Arc<Mutex<GroupCipher>>,
    /// Grows with each line. What comes from the old ones does not count.
    attempt: u32,
    line: Option<Line>,
    /// When to join again.
    retry: Option<Instant>,
}

/// Passes on what happens on a line with this number. Returns whether anyone listens.
pub trait Tell: Fn(SeatId, u32, Happened) -> bool + Clone + Send + 'static {}
impl<T: Fn(SeatId, u32, Happened) -> bool + Clone + Send + 'static> Tell for T {}

impl Seat {
    fn new(
        relay: RelayAddress,
        room: RoomId,
        ours: bool,
        call: &GroupCipher,
    ) -> tacita_core::Result<Self> {
        Ok(Self {
            relay,
            room,
            seat: RoomId::new()?.to_bytes(),
            ours,
            cipher: Arc::new(Mutex::new(call.camera(room)?)),
            attempt: 0,
            line: None,
            retry: None,
        })
    }

    fn join(&mut self, tell: impl Tell) {
        self.leave();
        self.retry = None;
        self.attempt += 1;
        let (relay, room, attempt) = (self.relay.clone(), self.room, self.attempt);
        let (seat, create) = (self.seat, self.ours);
        let cipher = self.cipher.clone();
        link::join(
            move || line::join(&relay, room, Place::Camera { seat, create }),
            move |packet| {
                let introduce = packet.first() == Some(&HERE);
                lock(&cipher).seal(packet, introduce).ok()
            },
            move |happened| tell(seat, attempt, happened),
        );
    }

    /// Without waiting for the relay to notice: it would go on sending pictures.
    fn leave(&mut self) {
        if let Some(line) = self.line.take() {
            line.cutter.cut();
        }
    }

    /// Returns a packet of someone in the group, if this is one. An error means that there is
    /// no way to join.
    fn obey(
        &mut self,
        attempt: u32,
        happened: Happened,
        now: Instant,
    ) -> Result<Option<Opened>, Error> {
        if attempt != self.attempt {
            if let Happened::Joined(Ok(Some(line))) = happened {
                line.cutter.cut();
            }
            return Ok(None);
        }
        match happened {
            Happened::Packet(packet) => return Ok(lock(&self.cipher).open(&packet).ok()),
            Happened::Joined(Ok(Some(line))) => self.line = Some(line),
            Happened::Joined(Err(Error::TooOld)) => return Err(Error::TooOld),
            // The camera has not come back yet, or the network is missing.
            Happened::Joined(_) | Happened::Ended => {
                self.line = None;
                self.retry = Some(now + RETRY);
            }
        }
        Ok(None)
    }

    fn say(&self, packet: Vec<u8>) {
        if let Some(line) = &self.line {
            line.leaving.say(packet);
        }
    }

    fn renew(&self, key: &GroupKey) {
        // Without the new key the others no longer understand, and it is seen.
        if let Ok(key) = key.camera(self.room) {
            lock(&self.cipher).renew(key);
        }
    }
}

impl Drop for Seat {
    fn drop(&mut self) {
        self.leave();
    }
}

/// The camera of this device.
pub struct Filming {
    seat: Seat,
    pace: Arc<Mutex<Pace>>,
    since: Instant,
    /// Whether it can be seen, and so the others can be told.
    pub open: bool,
    /// When someone who looks was last heard.
    seen: Option<Instant>,
    /// Someone needs to know who this is.
    greets: bool,
    said: Instant,
}

impl Filming {
    /// `pace` starts from nothing.
    pub fn new(
        relay: RelayAddress,
        call: &GroupCipher,
        pace: Arc<Mutex<Pace>>,
        now: Instant,
        tell: impl Tell,
    ) -> tacita_core::Result<Self> {
        let mut seat = Seat::new(relay, RoomId::new()?, true, call)?;
        *lock(&pace) = Pace::new(now);
        seat.join(tell);
        Ok(Self {
            seat,
            pace,
            since: now,
            open: false,
            seen: None,
            greets: false,
            said: now,
        })
    }

    pub fn room(&self) -> RoomId {
        self.seat.room
    }

    pub fn seat(&self) -> SeatId {
        self.seat.seat
    }

    pub fn obey(&mut self, attempt: u32, happened: Happened, now: Instant) -> Result<(), Error> {
        let opened = self.seat.obey(attempt, happened, now)?;
        if let Some(line) = &self.seat.line
            && !self.open
        {
            lock(&self.pace).allow(line.rate);
            self.open = true;
        }
        let Some(opened) = opened else { return Ok(()) };
        self.seen = Some(now);
        match opened.payload.split_first() {
            Some((&HERE, _)) => self.greets = true,
            Some((&SEES, rest)) => {
                if let Some((number, &[flags, ..])) = rest.split_first_chunk() {
                    // The first who sees a picture tells how the network of this device is.
                    // For the others it is already gone: they look after themselves.
                    let number = u32::from_be_bytes(*number);
                    lock(&self.pace).seen(number, flags & WANTS_KEY != 0, now);
                }
            }
            // From a later version.
            _ => {}
        }
        Ok(())
    }

    pub fn show(&self, picture: &[u8], now: Instant) {
        let Some(line) = &self.seat.line else { return };
        let number = lock(&self.pace).sent(picture.len(), now);
        // Too large only if something is wrong. The others will ask for another.
        let pieces = video::split(number, picture).unwrap_or_default();
        let time = clock(self.since, now).to_be_bytes();
        let packets = pieces.iter().map(|it| [&[SHOWS][..], &time, it].concat());
        line.leaving.show(packets.collect());
    }

    /// To be called often. `cameras` is how many are on, with this one.
    pub fn pass_time(&mut self, cameras: usize, now: Instant, tell: impl Tell) {
        if self.seat.retry.is_some_and(|when| now >= when) {
            self.seat.join(tell);
        }
        if std::mem::take(&mut self.greets) || now - self.said >= STAY {
            self.said = now;
            self.seat.say(vec![HERE]);
        }
        let watched = self.seen.is_some_and(|seen| now - seen < GONE_AFTER);
        let mut pace = lock(&self.pace);
        pace.share(cameras);
        pace.open(watched);
    }

    pub fn renew(&self, key: &GroupKey) {
        self.seat.renew(key);
    }

    pub fn forget_previous(&self) {
        lock(&self.seat.cipher).forget_previous();
    }
}

impl Drop for Filming {
    fn drop(&mut self) {
        lock(&self.pace).open(false);
    }
}

/// How much later than usual pictures arrive.
struct Lateness {
    since: Instant,
    /// The shortest journeys, in this period and in the one before. They are not true ones,
    /// because the two clocks are different.
    quickest: [Option<i64>; 2],
    period: Instant,
    late: Option<Instant>,
}

impl Lateness {
    /// Later than this, a voice on the same network would be late too.
    const LATE: i64 = 400;
    /// How long the usual time is remembered: networks change.
    const REMEMBER: Duration = Duration::from_secs(20);
    /// Everybody is late for a moment, now and then.
    const PATIENCE: Duration = Duration::from_secs(3);

    fn new(now: Instant) -> Self {
        Self {
            since: now,
            quickest: [None; 2],
            period: now,
            late: None,
        }
    }

    /// Something that left at `sent`, for whoever sends, has arrived.
    fn arrive(&mut self, sent: u32, now: Instant) {
        let took = i64::from(clock(self.since, now)) - i64::from(sent);
        if now - self.period >= Self::REMEMBER {
            self.quickest = [None, self.quickest[0]];
            self.period = now;
        }
        let quickest = &mut self.quickest[0];
        *quickest = Some(quickest.map_or(took, |it| it.min(took)));
        let usual = self.quickest.iter().flatten().min().copied();
        if took - usual.unwrap_or(took) < Self::LATE {
            self.late = None;
        } else {
            self.late.get_or_insert(now);
        }
    }

    fn is_serious(&self, now: Instant) -> bool {
        let late = self.late;
        late.is_some_and(|since| now - since >= Self::PATIENCE)
    }
}

/// The camera of someone else, that this device looks at.
pub struct Watching {
    seat: Seat,
    /// Whose it is.
    pub owner: Tag,
    assembler: Assembler,
    lateness: Lateness,
    /// When the owner was last heard, or awaited.
    heard: Instant,
    /// Whether they know who this device is.
    met: bool,
    said: Instant,
}

impl Watching {
    pub fn new(
        relay: RelayAddress,
        call: &GroupCipher,
        (owner, room): (Tag, RoomId),
        now: Instant,
        tell: impl Tell,
    ) -> tacita_core::Result<Self> {
        let mut seat = Seat::new(relay, room, false, call)?;
        seat.join(tell);
        Ok(Self {
            seat,
            owner,
            assembler: Assembler::default(),
            lateness: Lateness::new(now),
            heard: now,
            met: false,
            said: now,
        })
    }

    pub fn room(&self) -> RoomId {
        self.seat.room
    }

    pub fn seat(&self) -> SeatId {
        self.seat.seat
    }

    /// Returns a picture, if it is complete now.
    pub fn obey(&mut self, attempt: u32, happened: Happened, now: Instant) -> Option<Picture> {
        let joined = matches!(happened, Happened::Joined(Ok(Some(_))));
        let opened = self.seat.obey(attempt, happened, now).ok()?;
        if joined && self.seat.line.is_some() {
            self.heard = now;
            self.describe(now);
        }
        // Another member could say something here, too.
        let opened = opened.filter(|opened| opened.from == self.owner)?;
        self.heard = now;
        // They answer only to whoever has introduced themselves.
        self.met = true;
        let (&says, rest) = opened.payload.split_first()?;
        if says != SHOWS {
            return None;
        }
        let (time, piece) = rest.split_first_chunk()?;
        self.lateness.arrive(u32::from_be_bytes(*time), now);
        let seen = self.assembler.seen;
        let picture = self.assembler.add(piece);
        if self.assembler.seen != seen {
            // Whoever sends is waiting for it, to know how the network is.
            self.say_what_it_sees();
        }
        picture
    }

    fn say_what_it_sees(&self) {
        let flags = u8::from(self.assembler.wants_key()) * WANTS_KEY;
        let number = self.assembler.seen.to_be_bytes();
        self.seat.say([&[SEES][..], &number, &[flags]].concat());
    }

    fn describe(&mut self, now: Instant) {
        self.said = now;
        self.seat.say(vec![HERE]);
        self.say_what_it_sees();
    }

    /// The decoder has lost its way.
    pub fn start_again(&mut self) {
        self.assembler.start_again();
        self.say_what_it_sees();
    }

    /// To be called often.
    pub fn pass_time(&mut self, now: Instant, tell: impl Tell) {
        let dead = self.seat.line.is_some() && now - self.heard >= GONE_AFTER;
        if dead || self.seat.retry.is_some_and(|when| now >= when) {
            self.seat.join(tell);
        }
        let fine = self.met && !self.assembler.wants_key();
        if now - self.said >= if fine { STAY } else { REPEAT } {
            self.describe(now);
        }
    }

    /// The pictures have been arriving late for a while.
    pub fn is_late(&self, now: Instant) -> bool {
        self.lateness.is_serious(now)
    }

    pub fn renew(&self, key: &GroupKey) {
        self.seat.renew(key);
    }

    pub fn forget_previous(&self) {
        lock(&self.seat.cipher).forget_previous();
    }
}

/// Which cameras this device can watch. If all of them arrive late it is its own network
/// that is slow, so it gives up the last one, and tries again later. Whoever films does not
/// send worse pictures to everyone because of one.
pub struct Attention {
    wanted: Vec<Tag>,
    /// How many it can watch.
    room: usize,
    changed: Instant,
    /// How long to wait before trying one more.
    wait: Duration,
    /// Whether the last change was to try one more.
    trying: bool,
}

impl Attention {
    const SHORT: Duration = Duration::from_secs(20);
    const LONG: Duration = Duration::from_secs(160);

    pub fn new(now: Instant) -> Self {
        Self {
            wanted: Vec::new(),
            room: MOST,
            changed: now,
            wait: Self::SHORT,
            trying: false,
        }
    }

    /// Somebody looks at this camera, or no longer does.
    pub fn look(&mut self, tag: Tag, on: bool) {
        self.wanted.retain(|it| *it != tag);
        if on {
            self.wanted.push(tag);
        }
    }

    pub fn wants(&self, tag: Tag) -> bool {
        self.wanted.contains(&tag)
    }

    /// Whether it should be watched, among those that `exist`.
    pub fn watches(&self, tag: Tag, exist: impl Fn(Tag) -> bool) -> bool {
        let there = self.wanted.iter().filter(|tag| exist(**tag));
        there.take(self.room).any(|it| *it == tag)
    }

    /// `late` is whether all those that it watches, so many, are.
    pub fn pass_time(&mut self, late: bool, watched: usize, now: Instant) {
        let passed = now - self.changed;
        if late && watched > 0 && passed >= Lateness::PATIENCE {
            // If one more was too many it waits longer.
            if !self.trying {
                // It is still finding out how many are fine.
            } else if passed < Self::SHORT {
                self.wait = (self.wait * 2).min(Self::LONG);
            } else {
                self.wait = Self::SHORT;
            }
            self.trying = false;
            self.room = watched - 1;
            self.changed = now;
        } else if self.room < MOST && passed >= self.wait {
            self.room += 1;
            self.changed = now;
            self.trying = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tags(count: u64) -> Vec<Tag> {
        (0..count).map(Tag::from_number).collect()
    }

    fn seconds(seconds: u64) -> Duration {
        Duration::from_secs(seconds)
    }

    #[test]
    fn a_picture_is_late_only_if_it_lasts() {
        let start = Instant::now();
        let mut lateness = Lateness::new(start);
        // The clock of who sends began long before, and is about to begin again.
        let sent = |ms: u32| u32::MAX - 5000 + ms;
        let at = |ms: u32, took: u64| start + Duration::from_millis(u64::from(ms) + took);
        for ms in (0..3000).step_by(100) {
            lateness.arrive(sent(ms), at(ms, 80));
        }
        assert!(!lateness.is_serious(at(3000, 0)));
        // One moment does not count.
        lateness.arrive(sent(3000), at(3000, 900));
        lateness.arrive(sent(3950), at(3950, 100));
        assert!(lateness.late.is_none());
        lateness.arrive(sent(4000), at(4000, 600));
        assert!(!lateness.is_serious(at(4000, 3599)));
        lateness.arrive(sent(4500), at(4500, 2000));
        assert!(lateness.is_serious(at(4000, 3600)));
        // What was usual is forgotten in the end.
        let mut lateness = Lateness::new(start);
        lateness.arrive(0, at(0, 50));
        for ms in (1000..45_000).step_by(1000) {
            lateness.arrive(ms, at(ms, 800));
        }
        assert!(lateness.late.is_none());
    }

    #[test]
    fn a_slow_network_sees_fewer_cameras() {
        let start = Instant::now();
        let mut attention = Attention::new(start);
        let all = tags(4);
        for tag in &all {
            attention.look(*tag, true);
        }
        attention.look(all[3], false);
        let watched = |attention: &Attention| {
            let watches = |tag: &&Tag| attention.watches(**tag, |tag| tag != all[0]);
            all.iter().filter(watches).copied().collect::<Vec<_>>()
        };
        assert_eq!(watched(&attention), all[1..3]);
        let mut now = start + seconds(3);
        attention.pass_time(true, 2, now);
        assert_eq!(watched(&attention), [all[1]], "the first remains");
        assert!(attention.wants(all[2]));
        // What was on its way is still arriving.
        attention.pass_time(true, 1, now + seconds(2));
        assert_eq!(watched(&attention).len(), 1);
        now += seconds(3);
        attention.pass_time(true, 1, now);
        assert!(watched(&attention).is_empty());

        // It tries again, and less and less often if it is of no use.
        for wait in [20, 40, 80, 160, 160] {
            attention.pass_time(false, 0, now + seconds(wait) - Duration::from_millis(1));
            assert!(watched(&attention).is_empty(), "{wait}");
            now += seconds(wait);
            attention.pass_time(false, 0, now);
            assert_eq!(watched(&attention).len(), 1, "{wait}");
            now += seconds(5);
            attention.pass_time(true, 1, now);
        }
        now += seconds(160);
        attention.pass_time(false, 0, now);
        now += seconds(160);
        attention.pass_time(false, 1, now);
        assert_eq!(watched(&attention).len(), 2);
        now += seconds(60);
        attention.pass_time(true, 2, now);
        assert_eq!(attention.wait, Attention::SHORT, "it was fine for a while");
    }
}
