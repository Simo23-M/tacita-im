//! The pictures of a call, on their way through packets made for sound. See ADR 0029.
//!
//! [`split`] and [`Assembler`] take a picture apart and put it together again. [`Pace`]
//! decides how many can leave, and how good. Nothing here knows of threads or networks.
//!
//! Pictures are VP8: a key picture stands alone, and each of the others changes the one
//! before it. If one is lost, nothing can be shown until the next key picture.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// Most bytes of a picture in one packet.
const PIECE: usize = 1024;
/// Pieces are filled up to a multiple of this, to say less about what moves.
const STEP: usize = 256;
const MOST_PIECES: usize = 128;
/// Largest picture, in bytes. Far more than these qualities need.
pub const MOST_BYTES: usize = PIECE * MOST_PIECES;
/// Largest side of a picture, in pixels. The app sends at most 640.
pub const MOST_PIXELS: u16 = 1280;

/// The number of the picture, of the piece, how many there are, and the bytes in use.
const HEADER: usize = 4 + 1 + 1 + 2;

/// Takes a picture apart. `None` if it is empty or too large.
pub fn split(number: u32, picture: &[u8]) -> Option<Vec<Vec<u8>>> {
    if picture.is_empty() || picture.len() > MOST_BYTES {
        return None;
    }
    let pieces = picture.chunks(PIECE);
    let count = u8::try_from(pieces.len()).ok()?;
    let pieces = pieces.zip(0u8..).map(|(piece, index)| {
        let used = u16::try_from(piece.len()).expect("at most a piece");
        let mut packet = Vec::with_capacity(HEADER + PIECE);
        packet.extend(number.to_be_bytes());
        packet.extend([index, count]);
        packet.extend(used.to_be_bytes());
        packet.extend(piece);
        packet.resize(HEADER + piece.len().next_multiple_of(STEP), 0);
        packet
    });
    Some(pieces.collect())
}

/// A picture that has arrived.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picture {
    pub data: Vec<u8>,
    /// Width and height, for a key picture. The others are as large as the last of these.
    pub size: Option<(u16, u16)>,
}

impl Picture {
    /// Looks at the first bytes, and refuses what no decoder should see: they are written
    /// by someone else.
    fn new(data: Vec<u8>) -> Option<Self> {
        let &[tag, _, _, ref rest @ ..] = &data[..] else {
            return None;
        };
        // The lowest bit is zero in a key picture.
        if tag & 1 == 1 {
            return Some(Self { data, size: None });
        }
        let &[0x9d, 0x01, 0x2a, a, b, c, d, ..] = rest else {
            return None;
        };
        // The two highest bits ask for a larger drawing.
        let side = |low, high| u16::from_le_bytes([low, high]) & 0x3fff;
        let size = (side(a, b), side(c, d));
        let fine = |side| (1..=MOST_PIXELS).contains(&side);
        (fine(size.0) && fine(size.1)).then_some(Self {
            data,
            size: Some(size),
        })
    }
}

/// Puts pictures together. Packets arrive in order, but some may be missing.
#[derive(Default)]
pub struct Assembler {
    /// The number of the picture that is arriving, how many pieces it has, and which is
    /// next.
    arriving: Option<(u32, u8, u8)>,
    data: Vec<u8>,
    /// The last that was complete. `None` until a key picture arrives.
    last: Option<u32>,
    /// The last seen, complete or not, to tell the other side.
    pub seen: u32,
}

impl Assembler {
    /// Takes a piece. Returns the picture if it was the last one and it can be shown.
    pub fn add(&mut self, packet: &[u8]) -> Option<Picture> {
        let (number, packet) = packet.split_first_chunk()?;
        let number = u32::from_be_bytes(*number);
        let &[index, count, high, low, ref piece @ ..] = packet else {
            return None;
        };
        let piece = piece.get(..u16::from_be_bytes([high, low]).into())?;
        if index == 0 {
            self.data.clear();
            self.arriving = Some((number, count, 0));
        }
        if self.arriving != Some((number, count, index))
            || self.data.len() + piece.len() > MOST_BYTES
        {
            self.arriving = None;
            return None;
        }
        self.data.extend(piece);
        self.arriving = Some((number, count, index + 1));
        if index + 1 < count {
            return None;
        }
        self.arriving = None;
        self.seen = number;
        let picture = Picture::new(std::mem::take(&mut self.data));
        let follows = self
            .last
            .is_some_and(|last| last.checked_add(1) == Some(number));
        let picture = picture.filter(|picture| picture.size.is_some() || follows);
        self.last = picture.is_some().then_some(number);
        picture
    }

    /// Only a key picture can be shown now.
    pub fn wants_key(&self) -> bool {
        self.last.is_none()
    }

    /// The decoder has lost its way, or was not there.
    pub fn start_again(&mut self) {
        self.last = None;
    }
}

/// How the next picture must be.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Order {
    /// Bits in a second.
    pub rate: u32,
    /// It must stand alone.
    pub key: bool,
    /// The longest side of the picture, in pixels.
    pub side: u16,
}

/// The least that still shows something, in bits each second.
const LEAST: u32 = 100_000;
/// More would not be seen at this size.
const MOST: u32 = 1_200_000;
/// To start with, until it is known how much the network can carry.
const START: u32 = 350_000;
/// Twenty pictures a second are enough for a face, and ten if there is little room.
const OFTEN: Duration = Duration::from_millis(48);
const SELDOM: Duration = Duration::from_millis(98);
const LITTLE: u32 = 250_000;
/// What a relay that does not say it allows each side, in bytes each second.
const OLD_RELAY: u32 = 32 * 1024;
/// What sound and packets need, in bytes each second.
const OTHERS: u32 = 8 * 1024;
/// How much later than usual a picture can be seen before sending less.
const LATE: Duration = Duration::from_millis(120);
/// The same before stopping until something is seen.
const TOO_LATE: Duration = Duration::from_millis(350);
/// After this, what has not been seen never will.
const GONE: Duration = Duration::from_secs(3);
/// How often to send more, or less.
const TRY_MORE: Duration = Duration::from_secs(1);
const TRY_LESS: Duration = Duration::from_millis(400);
/// How long the usual time is remembered: people move, and so do their networks.
const REMEMBER: Duration = Duration::from_secs(20);
/// Between key pictures asked by the other side, which are large.
const KEYS: Duration = Duration::from_millis(700);

/// What is left for pictures.
fn room(rate: u32) -> u32 {
    rate.saturating_sub(OTHERS).max(1024)
}

/// Decides which pictures to send. The other side says which it has seen: if that takes
/// longer than usual they are waiting somewhere, and the voice with them.
pub struct Pace {
    /// Whether someone is looking.
    open: bool,
    /// Bytes each second that the relay leaves for pictures.
    room: u32,
    /// How many cameras are on in the call.
    cameras: u32,
    rate: u32,
    number: u32,
    /// Sent and not seen yet.
    flying: VecDeque<(u32, Instant)>,
    /// The shortest time to be seen, in this period and in the one before.
    quickest: [Option<Duration>; 2],
    period: Instant,
    /// When the rate has changed.
    changed: Instant,
    /// When the relay will have made room for what was sent.
    paid: Instant,
    asked: Option<Instant>,
    wants_key: bool,
    last_key: Option<Instant>,
}

impl Pace {
    pub fn new(now: Instant) -> Self {
        Self {
            open: false,
            room: room(OLD_RELAY),
            cameras: 1,
            rate: START,
            number: 0,
            flying: VecDeque::new(),
            quickest: [None; 2],
            period: now,
            changed: now,
            paid: now,
            asked: None,
            wants_key: true,
            last_key: None,
        }
    }

    /// `rate` is what the relay lets each side send, in bytes each second. To be told before
    /// anything is sent.
    pub fn allow(&mut self, rate: Option<u32>) {
        self.room = room(rate.unwrap_or(OLD_RELAY));
        self.rate = self.rate.min(self.most());
    }

    /// How many cameras are on. Together they take no more than one alone, for whoever sees
    /// them all.
    pub fn share(&mut self, cameras: usize) {
        self.cameras = u32::try_from(cameras).unwrap_or(u32::MAX).max(1);
        self.rate = self.rate.min(self.most());
    }

    /// With some margin: encoders do not always obey.
    fn most(&self) -> u32 {
        let most = self.room.saturating_mul(8) / 5 * 4;
        most.min(MOST / self.cameras).clamp(LEAST, MOST)
    }

    /// The longest side that a picture should have, in pixels. Many are seen small.
    fn side(&self) -> u16 {
        match self.cameras {
            0..=2 => 640,
            3 | 4 => 480,
            _ => 320,
        }
    }

    /// Whether the other side is looking.
    pub fn open(&mut self, open: bool) {
        if open && !self.open {
            self.flying.clear();
            self.wants_key = true;
        }
        self.open = open;
    }

    /// Whether to send a picture now, and how. Ask for each one that the camera takes.
    pub fn next(&mut self, now: Instant) -> Option<Order> {
        if !self.open {
            return None;
        }
        if let Some(&(_, oldest)) = self.flying.front() {
            let waited = now - oldest;
            if waited >= GONE {
                // The line has probably been replaced.
                self.flying.clear();
                self.wants_key = true;
                self.slow_down(now);
            } else if waited >= self.usual() + TOO_LATE {
                self.slow_down(now);
                return None;
            }
        }
        let interval = if self.rate < LITTLE { SELDOM } else { OFTEN };
        let soon = self.asked.is_some_and(|asked| now - asked < interval);
        // A key picture can take a while to pay: a little debt is fine.
        if soon || self.paid > now + LATE {
            return None;
        }
        self.asked = Some(now);
        let recent = self.last_key.is_some_and(|last| now - last < KEYS);
        let key = self.wants_key && !recent;
        if key {
            self.last_key = Some(now);
            self.wants_key = false;
        }
        Some(Order {
            rate: self.rate,
            key,
            side: self.side(),
        })
    }

    /// A picture leaves, in so many bytes. Returns its number.
    pub fn sent(&mut self, bytes: usize, now: Instant) -> u32 {
        self.number = self.number.wrapping_add(1);
        self.flying.push_back((self.number, now));
        let cost = Duration::from_secs_f64(bytes as f64 / f64::from(self.room));
        self.paid = self.paid.max(now) + cost;
        self.number
    }

    /// The other side has seen this picture, and perhaps needs a key picture.
    pub fn seen(&mut self, number: u32, wants_key: bool, now: Instant) {
        self.wants_key |= wants_key;
        let mut sent = None;
        // Those before it are lost, or were seen without a word.
        while let Some(&(first, at)) = self.flying.front()
            && first <= number
        {
            self.flying.pop_front();
            sent = Some(at);
        }
        let Some(sent) = sent else { return };
        let took = now - sent;
        if now - self.period >= REMEMBER {
            self.quickest = [None, self.quickest[0]];
            self.period = now;
        }
        let quickest = &mut self.quickest[0];
        *quickest = Some(quickest.map_or(took, |it| it.min(took)));
        let late = took - self.usual();
        if late >= LATE {
            self.slow_down(now);
        } else if late < LATE / 3 && now - self.changed >= TRY_MORE {
            self.rate = (self.rate / 100 * 108).min(self.most());
            self.changed = now;
        }
    }

    /// How long it takes to be seen when nothing waits.
    fn usual(&self) -> Duration {
        let known = self.quickest.iter().flatten();
        known.min().copied().unwrap_or(LATE)
    }

    fn slow_down(&mut self, now: Instant) {
        if now - self.changed >= TRY_LESS {
            self.rate = (self.rate / 100 * 75).max(LEAST);
            self.changed = now;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(width: u16, height: u16, length: usize) -> Vec<u8> {
        let mut data = vec![0x10, 0, 0, 0x9d, 0x01, 0x2a];
        data.extend(width.to_le_bytes());
        data.extend(height.to_le_bytes());
        data.resize(length, 7);
        data
    }

    fn change(length: usize) -> Vec<u8> {
        vec![1; length]
    }

    fn add(assembler: &mut Assembler, number: u32, picture: &[u8]) -> Option<Picture> {
        let mut pieces = split(number, picture).unwrap();
        let last = pieces.pop().unwrap();
        for piece in pieces {
            assert_eq!(assembler.add(&piece), None);
        }
        assembler.add(&last)
    }

    #[test]
    fn pictures_survive_the_journey() {
        let mut assembler = Assembler::default();
        for (number, length) in (1..).zip([10, PIECE, PIECE + 1, MOST_BYTES]) {
            let picture = key(640, 480, length);
            let arrived = add(&mut assembler, number, &picture).unwrap();
            assert_eq!((arrived.data, arrived.size), (picture, Some((640, 480))));
            assert_eq!(assembler.seen, number);
        }
        // The two highest bits of a side are not part of it.
        let large = add(&mut assembler, 9, &key(640 | 0x4000, 480 | 0x8000, 50));
        assert_eq!(large.unwrap().size, Some((640, 480)));
        assert_eq!(split(1, &[]), None);
        assert_eq!(split(1, &vec![0; MOST_BYTES + 1]), None);
        // Whoever counts bytes sees only steps.
        let length = |bytes| split(1, &change(bytes)).unwrap()[0].len();
        assert_eq!((length(1), length(STEP)), (HEADER + STEP, HEADER + STEP));
        assert_eq!(length(STEP + 1), HEADER + 2 * STEP);
    }

    #[test]
    fn after_a_loss_only_a_key_picture_is_shown() {
        let mut assembler = Assembler::default();
        assert!(assembler.wants_key());
        assert_eq!(add(&mut assembler, 1, &change(5)), None);
        assert!(add(&mut assembler, 2, &key(320, 240, 5000)).is_some());
        assert!(!assembler.wants_key());
        assert!(add(&mut assembler, 3, &change(3000)).is_some());
        // A piece in the middle is lost.
        let pieces = split(4, &change(3000)).unwrap();
        assert_eq!(assembler.add(&pieces[0]), None);
        assert_eq!(assembler.add(&pieces[2]), None);
        assert_eq!(add(&mut assembler, 5, &change(5)), None);
        assert!(assembler.wants_key());
        assert_eq!(assembler.seen, 5, "it is told anyway");
        let pieces = split(6, &change(3000)).unwrap();
        assert_eq!(assembler.add(&pieces[0]), None);
        let whole = add(&mut assembler, 6, &key(320, 240, 50)).unwrap();
        assert_eq!(whole.data.len(), 50, "nothing is left of the one before");
        // A whole one is lost.
        assert_eq!(add(&mut assembler, 8, &change(5)), None);
        assert!(add(&mut assembler, 9, &key(320, 240, 50)).is_some());
        assembler.start_again();
        assert_eq!(add(&mut assembler, 10, &change(5)), None);
        // One piece too many changes nothing.
        assert!(add(&mut assembler, 11, &key(320, 240, 50)).is_some());
        let mut extra = split(11, &change(5)).unwrap().remove(0);
        extra[4] = 1;
        assert_eq!(assembler.add(&extra), None);
        assert!(add(&mut assembler, 12, &change(5)).is_some());
    }

    #[test]
    fn what_no_decoder_should_see_is_refused() {
        let mut bad = key(640, 480, 50);
        bad[3] = 0;
        for picture in [
            key(0, 480, 50),
            key(640, 0, 50),
            key(MOST_PIXELS + 1, 480, 50),
            key(640, 0x3fff, 50),
            key(640, 480, 50)[..9].to_vec(),
            vec![1, 1, 1],
            bad,
        ] {
            let mut assembler = Assembler::default();
            assert_eq!(add(&mut assembler, 1, &picture), None);
            assert!(assembler.wants_key());
        }
        // Pieces that do not add up. None of them must stop the program.
        let good = split(1, &key(640, 480, 50)).unwrap().remove(0);
        for (at, value) in [(4, 1), (4, 255), (5, 0), (5, 255), (6, 255), (7, 255)] {
            let mut piece = good.clone();
            piece[at] = value;
            let mut assembler = Assembler::default();
            let _ = assembler.add(&piece);
            let _ = assembler.add(&piece);
            assert!(add(&mut assembler, 2, &key(640, 480, 50)).is_some());
        }
        let mut assembler = Assembler::default();
        for length in 0..good.len() {
            assert_eq!(assembler.add(&good[..length.min(HEADER + 49)]), None);
        }
        // One that never ends cannot fill the memory.
        let full = split(1, &key(640, 480, PIECE)).unwrap().remove(0);
        for index in 0..=255 {
            let mut piece = full.clone();
            (piece[4], piece[5]) = (index, 255);
            assembler.add(&piece);
            assert!(assembler.data.len() <= MOST_BYTES);
        }
    }

    /// A network that carries so many bytes each second, and takes `delay` for each way.
    struct Network {
        pace: Pace,
        now: Instant,
        speed: f64,
        delay: Duration,
        /// When it will have carried all that it has.
        free: Instant,
        /// When each picture will have been seen, and its answer is back.
        answers: VecDeque<(Instant, u32)>,
        keys: usize,
        /// How many times larger than asked its pictures are.
        excess: usize,
    }

    /// What happened in some time.
    #[derive(Default, Debug)]
    struct Summary {
        bytes: usize,
        pictures: usize,
        /// How long the last picture had to wait, at worst.
        worst: Duration,
    }

    impl Network {
        fn new(speed: usize, relay: Option<u32>) -> Self {
            let now = Instant::now();
            let mut pace = Pace::new(now);
            pace.allow(relay);
            pace.open(true);
            Self {
                pace,
                now,
                speed: speed as f64,
                delay: Duration::from_millis(30),
                free: now,
                answers: VecDeque::new(),
                keys: 0,
                excess: 1,
            }
        }

        fn run(&mut self, seconds: u32) -> Summary {
            let mut summary = Summary::default();
            // A camera that takes 30 pictures a second.
            for _ in 0..seconds * 30 {
                self.now += Duration::from_micros(33_333);
                while let Some(&(when, number)) = self.answers.front()
                    && when <= self.now
                {
                    self.answers.pop_front();
                    self.pace.seen(number, false, when);
                }
                let Some(order) = self.pace.next(self.now) else {
                    continue;
                };
                let usual = order.rate as usize / 8 / 15 * self.excess;
                let bytes = if order.key { usual * 5 } else { usual };
                self.keys += usize::from(order.key);
                let number = self.pace.sent(bytes, self.now);
                let takes = Duration::from_secs_f64(bytes as f64 / self.speed);
                self.free = self.free.max(self.now) + takes;
                self.answers.push_back((self.free + 2 * self.delay, number));
                summary.bytes += bytes;
                summary.pictures += 1;
                summary.worst = summary.worst.max(self.free - self.now);
            }
            summary
        }
    }

    #[test]
    fn a_good_network_gets_the_best_pictures() {
        let mut network = Network::new(1_000_000, Some(160 * 1024));
        network.run(30);
        let summary = network.run(10);
        let rate = network.pace.rate;
        assert!((MOST / 4 * 3..=MOST).contains(&rate), "{rate}");
        assert!(summary.pictures >= 140, "{summary:?}");
        assert!(summary.worst < Duration::from_millis(50), "{summary:?}");
        assert_eq!(network.keys, 1);
    }

    #[test]
    fn a_poor_network_is_not_filled() {
        let speed = 30_000;
        let mut network = Network::new(speed, Some(160 * 1024));
        network.run(20);
        let summary = network.run(30);
        assert!(summary.worst < Duration::from_millis(500), "{summary:?}");
        assert!(summary.bytes > speed * 30 / 2, "{summary:?}");
        // It becomes worse, and then good.
        network.speed = 15_000.0;
        network.run(20);
        let summary = network.run(20);
        assert!(summary.worst < Duration::from_millis(600), "{summary:?}");
        assert!(summary.pictures > 60, "{summary:?}");
        network.speed = 500_000.0;
        let before = network.pace.rate;
        network.run(20);
        assert!(network.pace.rate > before * 2, "{}", network.pace.rate);
    }

    #[test]
    fn the_relay_is_never_asked_for_more_than_it_gives() {
        for rate in [Some(64 * 1024), Some(16 * 1024), None] {
            let mut network = Network::new(1_000_000, rate);
            network.run(20);
            let summary = network.run(20);
            let most = rate.unwrap_or(OLD_RELAY) as usize - OTHERS as usize;
            assert!(summary.bytes <= most * 21, "{rate:?} {summary:?}");
            assert!(summary.bytes >= most * 8, "{rate:?} {summary:?}");
            // The encoder is asked for a bit less, and few pictures share it if it is little.
            let most_asked = (most * 8 / 100 * 81).max(LEAST as usize);
            assert!(network.pace.rate as usize <= most_asked);
            assert!(network.pace.rate > LITTLE || summary.pictures <= 210);
            // Also if the encoder does not obey.
            network.excess = 4;
            network.run(5);
            let summary = network.run(20);
            assert!(summary.bytes <= most * 21, "{rate:?} {summary:?}");
        }
        let mut pace = Pace::new(Instant::now());
        pace.allow(Some(1));
        assert_eq!(pace.rate, LEAST, "it is worth trying");
        // Nor for more than is of use.
        let mut network = Network::new(1_000_000, Some(1024 * 1024));
        network.run(60);
        assert_eq!(network.pace.rate, MOST);
    }

    /// Sends a picture that is seen after so many milliseconds, and tells the new rate.
    fn exchange(pace: &mut Pace, now: &mut Instant, milliseconds: u64) -> u32 {
        *now += Duration::from_millis(200);
        let number = pace.sent(10, *now);
        pace.seen(number, false, *now + Duration::from_millis(milliseconds));
        pace.rate
    }

    #[test]
    fn delays_lower_the_rate_and_calm_raises_it() {
        let mut now = Instant::now();
        let mut pace = Pace::new(now);
        pace.allow(Some(160 * 1024));
        pace.open(true);
        assert_eq!(exchange(&mut pace, &mut now, 50), START);
        // Neither good nor bad.
        for _ in 0..10 {
            assert_eq!(exchange(&mut pace, &mut now, 50 + 100), START);
        }
        let lower = exchange(&mut pace, &mut now, 50 + 130);
        assert!(lower < START);
        // The same delay is not counted twice.
        assert_eq!(exchange(&mut pace, &mut now, 50 + 130), lower);
        assert!(exchange(&mut pace, &mut now, 50 + 130) < lower);
        for _ in 0..30 {
            exchange(&mut pace, &mut now, 50 + 130);
        }
        assert_eq!(pace.rate, LEAST);
        // Slowly.
        now += TRY_MORE;
        let higher = exchange(&mut pace, &mut now, 50);
        assert!(higher > LEAST);
        assert_eq!(exchange(&mut pace, &mut now, 50), higher);
        now += TRY_MORE;
        assert!(exchange(&mut pace, &mut now, 50) > higher);
    }

    #[test]
    fn another_network_may_be_slower_without_being_full() {
        let mut now = Instant::now();
        let mut pace = Pace::new(now);
        pace.allow(Some(160 * 1024));
        pace.open(true);
        exchange(&mut pace, &mut now, 50);
        now += REMEMBER;
        let lower = exchange(&mut pace, &mut now, 300);
        assert!(lower < START, "it is too early to say");
        now += REMEMBER;
        exchange(&mut pace, &mut now, 300);
        let before = pace.rate;
        now += TRY_MORE;
        assert!(exchange(&mut pace, &mut now, 300) > before);
    }

    #[test]
    fn cameras_share_the_network() {
        let now = Instant::now();
        let mut pace = Pace::new(now);
        pace.allow(Some(160 * 1024));
        let found = [1, 2, 3, 4, 5, 6, 100].map(|cameras| {
            pace.share(cameras);
            (pace.most() / 1000, pace.side())
        });
        let expected = [
            (996, 640),
            (600, 640),
            (400, 480),
            (300, 480),
            (240, 320),
            (200, 320),
            (100, 320),
        ];
        assert_eq!(found, expected);
        assert_eq!(pace.rate, LEAST, "it does not wait to go down");
        pace.share(1);
        assert_eq!(pace.rate, LEAST, "it goes up when it is known to be fine");
    }

    #[test]
    fn the_first_who_sees_a_picture_tells_how_the_network_is() {
        let mut now = Instant::now();
        let mut pace = Pace::new(now);
        pace.allow(Some(160 * 1024));
        pace.open(true);
        let ms = Duration::from_millis;
        for _ in 0..200 {
            if pace.next(now).is_some() {
                let number = pace.sent(1000, now);
                pace.seen(number, false, now + ms(20));
                // Someone else, far behind.
                pace.seen(number.saturating_sub(20), false, now + ms(21));
                pace.seen(number, false, now + ms(45));
            }
            now += ms(50);
        }
        assert!(pace.rate > START, "{}", pace.rate);
    }

    #[test]
    fn nothing_is_sent_to_those_who_do_not_look() {
        let now = Instant::now();
        let mut pace = Pace::new(now);
        assert_eq!(pace.next(now), None);
        pace.open(true);
        assert!(pace.next(now).unwrap().key);
        assert_eq!(pace.next(now), None, "too soon");
        pace.sent(100, now);
        pace.seen(1, false, now + Duration::from_millis(50));
        let later = now + Duration::from_secs(2);
        assert!(!pace.next(later).unwrap().key);
        pace.open(false);
        assert_eq!(pace.next(later + SELDOM), None);
        // Whoever comes back has seen nothing of what came before.
        pace.sent(100, later);
        pace.open(true);
        let much_later = later + Duration::from_secs(1);
        assert!(pace.next(much_later).unwrap().key);
    }

    #[test]
    fn a_broken_line_does_not_stop_the_pictures_for_ever() {
        let mut now = Instant::now();
        let mut pace = Pace::new(now);
        pace.open(true);
        pace.next(now).unwrap();
        pace.sent(100, now);
        now += Duration::from_secs(1);
        let before = pace.rate;
        assert_eq!(pace.next(now), None, "nobody has seen the last one");
        assert!(pace.rate < before);
        now += GONE;
        assert!(pace.next(now).unwrap().key);
        // A key picture is not sent twice for the same loss.
        pace.sent(100, now);
        now += SELDOM * 3;
        pace.seen(2, true, now);
        assert!(!pace.next(now).unwrap().key);
        now += KEYS;
        assert!(pace.next(now).unwrap().key);
        // Nor is an old loss counted for ever.
        pace.sent(100, now);
        now += GONE;
        assert!(pace.next(now).unwrap().key);
        assert!(!pace.next(now + KEYS).unwrap().key);
    }
}
