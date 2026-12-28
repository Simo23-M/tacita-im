//! A call between two people, from the first ring to the end. See ADR 0028.
//!
//! [`Talk`] holds the rules and knows nothing of threads or networks. [`Call`] runs them:
//! one thread decides, and for each line to the relay one reads and one writes.
//!
//! Every packet says what its sender is doing, so losing one, or the whole line for a
//! while, does not leave the two sides in disagreement.

use std::collections::VecDeque;
use std::io;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use tacita_core::address::RelayAddress;
use tacita_core::call::{CallSecret, Cipher, Side};

use crate::line::{self, Cutter};
use crate::relay::Error;
use crate::video::{self, Assembler, Order, Pace, Picture};

/// How long the phone of the other side rings.
const RINGS_FOR: Duration = Duration::from_secs(60);
/// How long to look for the caller before deciding that they gave up.
const LOOK_FOR: Duration = Duration::from_secs(10);
/// A caller silent for longer has gone.
const GONE_AFTER: Duration = Duration::from_secs(15);
/// The same once they are talking: a phone may be changing network.
const LOST_AFTER: Duration = Duration::from_secs(30);
/// How often to say what this side is doing, if there is nothing else to say.
const REPEAT: Duration = Duration::from_secs(1);
/// After this silence something is wrong with one of the two lines.
const SUSPICIOUS: Duration = Duration::from_secs(4);
/// Between two attempts to join.
const RETRY: Duration = Duration::from_secs(1);
/// How often to look at the clock.
const TICK: Duration = Duration::from_millis(200);
/// Packets of voice that can wait to leave: a fifth of a second of voice. What comes later is lost,
/// which is better than hearing everything late.
const WAITING: usize = 10;
/// The same for pictures: two of the largest. [`Pace`] stops much earlier.
const WAITING_PICTURES: usize = 256;

/// What this side of a call is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    /// The caller is alone, or the callee is still looking for them.
    Reaching,
    /// The phone of the callee is ringing.
    Ringing,
    Talking,
    Ended(Ending),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ending {
    /// One of the two hung up after talking.
    HungUp,
    /// Nobody answered, or whoever called gave up.
    Unanswered,
    Declined,
    /// The callee is in another call.
    Busy,
    /// The network was missing for too long while talking.
    Lost,
    /// The relay cannot be used, so the call has not started.
    Failed,
}

/// The first byte of a packet: what its sender is doing.
const WAITS: u8 = 0;
/// Followed by the sound, if there is any.
const TALKS: u8 = 1;
const HUNG_UP: u8 = 2;
const DECLINED: u8 = 3;
const BUSY: u8 = 4;
/// Followed by a piece of a picture: see [`video::split`]. The sender is also talking.
const SHOWS: u8 = 5;
/// Followed by the number of the last picture that arrived, and by what this side does with
/// pictures. Whoever never says it comes from before there were any, and ignores both.
const SEES: u8 = 6;

/// It cannot show anything until a key picture.
const WANTS_KEY: u8 = 1;
/// Someone is looking at the pictures: sending them is not a waste.
const LOOKS: u8 = 2;
/// Its camera is on. Before an answer it comes after [`WAITS`], and announces a video call.
const FILMS: u8 = 4;

/// The rules of a call, seen by one side.
struct Talk {
    side: Side,
    phase: Phase,
    started: Instant,
    /// When the other side was last heard, if it ever was.
    heard: Option<Instant>,
    answered: Option<Instant>,
}

impl Talk {
    fn new(side: Side, now: Instant) -> Self {
        Self {
            side,
            phase: Phase::Reaching,
            started: now,
            heard: None,
            answered: None,
        }
    }

    /// What to tell the other side.
    fn says(&self) -> u8 {
        match self.phase {
            Phase::Reaching | Phase::Ringing => WAITS,
            Phase::Talking => TALKS,
            Phase::Ended(Ending::Declined) => DECLINED,
            Phase::Ended(Ending::Busy) => BUSY,
            Phase::Ended(_) => HUNG_UP,
        }
    }

    fn end(&mut self, ending: Ending) {
        if !matches!(self.phase, Phase::Ended(_)) {
            self.phase = Phase::Ended(ending);
        }
    }

    /// The other side says what it is doing. Words from later versions are ignored.
    fn hear(&mut self, says: u8, now: Instant) {
        self.heard = Some(now);
        let answered = self.phase == Phase::Talking;
        match says {
            WAITS if self.phase == Phase::Reaching => self.phase = Phase::Ringing,
            // Only the callee can answer.
            TALKS if self.side == Side::Caller => self.talk(now),
            HUNG_UP if answered => self.end(Ending::HungUp),
            HUNG_UP => self.end(Ending::Unanswered),
            DECLINED if self.side == Side::Caller => self.end(Ending::Declined),
            BUSY if self.side == Side::Caller => self.end(Ending::Busy),
            _ => {}
        }
    }

    fn talk(&mut self, now: Instant) {
        if matches!(self.phase, Phase::Reaching | Phase::Ringing) {
            self.phase = Phase::Talking;
            self.answered = Some(now);
        }
    }

    fn answer(&mut self, now: Instant) {
        if self.side == Side::Callee {
            self.talk(now);
        }
    }

    fn hang_up(&mut self) {
        self.end(match (self.phase, self.side) {
            (Phase::Talking, _) => Ending::HungUp,
            (_, Side::Caller) => Ending::Unanswered,
            (_, Side::Callee) => Ending::Declined,
        });
    }

    /// Nobody is in the room.
    fn find_nobody(&mut self) {
        // If the other side has been there it may come back.
        if self.heard.is_none() {
            self.end(Ending::Unanswered);
        }
    }

    fn pass_time(&mut self, now: Instant) {
        let silence = now - self.heard.unwrap_or(self.started);
        match (self.phase, self.side) {
            (Phase::Talking, _) if silence >= LOST_AFTER => self.end(Ending::Lost),
            (Phase::Reaching, Side::Callee) if silence >= LOOK_FOR => {
                self.end(Ending::Unanswered);
            }
            (Phase::Ringing, Side::Callee) if silence >= GONE_AFTER => {
                self.end(Ending::Unanswered);
            }
            (Phase::Reaching | Phase::Ringing, Side::Caller) if now - self.started >= RINGS_FOR => {
                self.end(Ending::Unanswered);
            }
            _ => {}
        }
    }

    /// Whether the other side should have been heard by now. While nobody has answered the
    /// caller may simply be alone.
    fn is_suspicious(&self, now: Instant) -> bool {
        let expects = self.side == Side::Callee || self.heard.is_some();
        let silence = now - self.heard.unwrap_or(self.started);
        expects && silence >= SUSPICIOUS
    }
}

/// How a call is going.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct State {
    pub phase: Phase,
    /// The other side has not been heard for a while.
    pub weak: bool,
    /// How long they have been talking.
    pub talked: Duration,
    /// The camera of the other side is on. While it rings, it will be.
    pub films: bool,
    /// The other side can receive pictures.
    pub sees: bool,
}

impl State {
    pub(crate) fn new(phase: Phase) -> Self {
        Self {
            phase,
            weak: false,
            talked: Duration::ZERO,
            films: false,
            sees: false,
        }
    }
}

/// What happens in a call.
pub enum Event {
    /// The caller is in the room: only now the callee can be told.
    Joined,
    /// After [`Phase::Ended`] nothing more follows.
    Phase(State),
    /// Sound from the other side, with a number that grows. Some may be missing.
    Voice(u64, Vec<u8>),
    /// What the camera of the other side sees.
    Picture(Picture),
    /// Why it has [`Ending::Failed`]. Comes before that.
    Failed(Error),
}

enum Command {
    Answer,
    HangUp,
    Refuse,
    Leave,
    Voice(Vec<u8>),
    Film(bool),
    Look(bool),
    StartAgain,
    Picture(Vec<u8>),
    /// From the line with this number.
    Joined(u32, Result<Option<Line>, Error>),
    Packet(u32, Vec<u8>),
    Ended(u32),
}

/// A call that is running. Copies are of the same call.
#[derive(Clone)]
pub struct Call {
    commands: Sender<Command>,
    pace: Arc<Mutex<Pace>>,
}

impl Call {
    /// Calls someone, or goes where someone is calling from. `on_event` is called from the
    /// thread of the call, with the call itself: what takes time holds it up. `films` is
    /// whether this side's camera is on, or will be.
    pub fn start(
        relay: RelayAddress,
        secret: CallSecret,
        side: Side,
        films: bool,
        on_event: impl FnMut(&Self, Event) + Send + 'static,
    ) -> tacita_core::Result<Self> {
        let (commands, arriving) = mpsc::channel();
        let call = Self {
            commands,
            pace: Arc::new(Mutex::new(Pace::new(Instant::now()))),
        };
        let running = Running {
            cipher: Arc::new(Mutex::new(secret.cipher(side)?)),
            relay,
            secret,
            talk: Talk::new(side, Instant::now()),
            films,
            looks: false,
            other: None,
            announced: false,
            assembler: Assembler::default(),
            told: State::new(Phase::Reaching),
            on_event: Box::new(on_event),
            itself: call.clone(),
            attempt: 0,
            joined: false,
            line: None,
            retry: None,
        };
        thread::spawn(move || running.run(&arriving));
        Ok(call)
    }

    // If the call has ended nobody listens, and that is fine.

    pub fn answer(&self) {
        let _ = self.commands.send(Command::Answer);
    }

    /// Ends the call, or declines it.
    pub fn hang_up(&self) {
        let _ = self.commands.send(Command::HangUp);
    }

    /// Tells the caller that this device is in another call.
    pub fn refuse(&self) {
        let _ = self.commands.send(Command::Refuse);
    }

    /// Ends the call without telling the other side, which is ending it too. No event
    /// follows.
    pub fn leave(&self) {
        let _ = self.commands.send(Command::Leave);
    }

    /// Sends a piece of sound. It is lost if nobody has answered yet.
    pub fn speak(&self, voice: Vec<u8>) {
        let _ = self.commands.send(Command::Voice(voice));
    }

    /// Says whether this side's camera is on.
    pub fn film(&self, on: bool) {
        let _ = self.commands.send(Command::Film(on));
    }

    /// Whether to send what the camera sees now, and how. Ask before each picture, and
    /// [`Call::show`] it only if there is an answer.
    pub fn next_picture(&self) -> Option<Order> {
        lock(&self.pace).next(Instant::now())
    }

    /// Sends a picture in VP8.
    pub fn show(&self, picture: Vec<u8>) {
        let _ = self.commands.send(Command::Picture(picture));
    }

    /// Says whether anybody looks at the pictures of the other side. Without, none arrive.
    pub fn look(&self, on: bool) {
        let _ = self.commands.send(Command::Look(on));
    }

    /// The pictures that arrived could not be shown: asks for one that stands alone.
    pub fn start_again(&self) {
        let _ = self.commands.send(Command::StartAgain);
    }
}

/// A connection to the room.
struct Line {
    leaving: Arc<Leaving>,
    cutter: Cutter,
    since: Instant,
    /// What the relay lets this side send: see [`Pace::allow`].
    rate: Option<u32>,
}

impl Drop for Line {
    fn drop(&mut self) {
        lock(&self.leaving.packets).ended = true;
        self.leaving.changed.notify_one();
    }
}

/// What waits to leave on a line. It is encrypted only when it goes, because numbers must
/// grow and the voice goes first.
#[derive(Default)]
struct Leaving {
    packets: Mutex<Packets>,
    changed: Condvar,
}

#[derive(Default)]
struct Packets {
    voice: VecDeque<Vec<u8>>,
    pictures: VecDeque<Vec<u8>>,
    /// The line ends after the last word. Pictures are not waited for.
    ended: bool,
}

impl Leaving {
    fn say(&self, packet: Vec<u8>) {
        let mut packets = lock(&self.packets);
        if packets.voice.len() < WAITING {
            packets.voice.push_back(packet);
            self.changed.notify_one();
        }
    }

    /// The last word, which is never lost.
    fn say_goodbye(&self, packet: Vec<u8>) {
        lock(&self.packets).voice.push_back(packet);
        self.changed.notify_one();
    }

    /// All the pieces or none.
    fn show(&self, pieces: Vec<Vec<u8>>) {
        let mut packets = lock(&self.packets);
        if packets.pictures.len() + pieces.len() <= WAITING_PICTURES {
            packets.pictures.extend(pieces);
            self.changed.notify_one();
        }
    }

    /// Waits for the next to go. `None` once the line has ended.
    fn next(&self) -> Option<Vec<u8>> {
        let mut packets = lock(&self.packets);
        loop {
            if let Some(packet) = packets.voice.pop_front() {
                return Some(packet);
            }
            if packets.ended {
                return None;
            }
            if let Some(packet) = packets.pictures.pop_front() {
                return Some(packet);
            }
            let changed = self.changed.wait(packets);
            packets = changed.unwrap_or_else(PoisonError::into_inner);
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What the other side says about pictures.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Sight {
    films: bool,
    looks: bool,
}

type OnEvent = Box<dyn FnMut(&Call, Event) + Send>;

struct Running {
    relay: RelayAddress,
    secret: CallSecret,
    cipher: Arc<Mutex<Cipher>>,
    talk: Talk,
    films: bool,
    looks: bool,
    /// Once it has said something.
    other: Option<Sight>,
    /// The caller has said that it will film.
    announced: bool,
    assembler: Assembler,
    /// The state of the last event, except for the time.
    told: State,
    on_event: OnEvent,
    itself: Call,
    /// Grows with each line. What comes from the old ones does not count.
    attempt: u32,
    joined: bool,
    line: Option<Line>,
    /// When to join again.
    retry: Option<Instant>,
}

impl Running {
    fn run(mut self, arriving: &Receiver<Command>) {
        self.join();
        let mut spoke = Instant::now();
        let mut looked = Instant::now();
        let mut described = Instant::now();
        loop {
            match arriving.recv_timeout(TICK.saturating_sub(looked.elapsed())) {
                Ok(Command::Leave) => return,
                Ok(Command::Voice(voice)) => {
                    if self.talk.phase == Phase::Talking {
                        self.say(&voice);
                        spoke = Instant::now();
                    }
                }
                Ok(command) => {
                    if self.obey(command) {
                        self.say_what_it_sees();
                        described = Instant::now();
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                // Impossible while this holds a sender.
                Err(RecvTimeoutError::Disconnected) => return,
            }
            // Also if packets never stop coming.
            if looked.elapsed() >= TICK {
                looked = Instant::now();
                self.look_around(looked);
            }
            let changed = self.told.phase != self.talk.phase;
            self.tell();
            let looks = self.other.is_some_and(|other| other.looks);
            let shows = self.talk.phase == Phase::Talking && self.films && looks;
            lock(&self.itself.pace).open(shows);
            if matches!(self.talk.phase, Phase::Ended(_)) {
                return self.say_goodbye();
            }
            if changed || spoke.elapsed() >= REPEAT {
                self.say(&[]);
                spoke = Instant::now();
            }
            if changed || described.elapsed() >= REPEAT {
                self.say_what_it_sees();
                described = Instant::now();
            }
        }
    }

    /// Returns whether the other side should know at once what this one does with pictures.
    fn obey(&mut self, command: Command) -> bool {
        let now = Instant::now();
        match command {
            Command::Film(on) => {
                self.films = on;
                return true;
            }
            Command::Look(on) => {
                self.looks = on;
                self.assembler.start_again();
                return true;
            }
            Command::StartAgain => {
                self.assembler.start_again();
                return true;
            }
            Command::Picture(picture) => self.show(&picture, now),
            Command::Answer => self.talk.answer(now),
            Command::HangUp => self.talk.hang_up(),
            Command::Refuse => self.talk.end(Ending::Busy),
            Command::Joined(attempt, line) if attempt == self.attempt => match line {
                Ok(Some(line)) => {
                    lock(&self.itself.pace).allow(line.rate);
                    self.line = Some(line);
                    self.say(&[]);
                    if !std::mem::replace(&mut self.joined, true) {
                        self.report(Event::Joined);
                    }
                }
                Ok(None) => {
                    self.talk.find_nobody();
                    self.retry = Some(now + RETRY);
                }
                // The callee keeps looking, for as long as the caller may be there.
                Err(error) if !self.joined && self.talk.side == Side::Caller => {
                    self.report(Event::Failed(error));
                    self.talk.end(Ending::Failed);
                }
                Err(_) => self.retry = Some(now + RETRY),
            },
            Command::Packet(attempt, packet) if attempt == self.attempt => {
                return self.hear(&packet, now);
            }
            Command::Ended(attempt) if attempt == self.attempt => {
                self.line = None;
                self.retry = Some(now + RETRY);
            }
            // From a line that does not count any more.
            Command::Joined(_, Ok(Some(line))) => line.cutter.cut(),
            _ => {}
        }
        false
    }

    /// Returns the same as [`Running::obey`].
    fn hear(&mut self, packet: &[u8], now: Instant) -> bool {
        // Anything else did not come from the other side.
        let opened = lock(&self.cipher).open(packet);
        let Ok((number, packet)) = opened else {
            return false;
        };
        let Some((&says, rest)) = packet.split_first() else {
            return false;
        };
        self.talk.hear(says, now);
        let talking = self.talk.phase == Phase::Talking;
        match says {
            WAITS => self.announced = rest.first().is_some_and(|flags| flags & FILMS != 0),
            TALKS if talking && !rest.is_empty() => {
                self.report(Event::Voice(number, rest.to_vec()));
            }
            // Pictures sent before it knew that nobody looks are not worth an answer.
            SHOWS if talking && self.looks => {
                let seen = self.assembler.seen;
                if let Some(picture) = self.assembler.add(rest) {
                    self.report(Event::Picture(picture));
                }
                // Whoever sends is waiting for it, to know how the network is.
                return self.assembler.seen != seen;
            }
            SEES if talking => {
                if let Some((number, &[flags, ..])) = rest.split_first_chunk() {
                    self.other = Some(Sight {
                        films: flags & FILMS != 0,
                        looks: flags & LOOKS != 0,
                    });
                    let wants_key = flags & WANTS_KEY != 0;
                    lock(&self.itself.pace).seen(u32::from_be_bytes(*number), wants_key, now);
                }
            }
            _ => {}
        }
        false
    }

    /// Sends a picture, if the encoder has not taken so long that nobody looks any more.
    fn show(&mut self, picture: &[u8], now: Instant) {
        let Some(line) = &self.line else { return };
        if self.talk.phase != Phase::Talking || !self.films {
            return;
        }
        let number = lock(&self.itself.pace).sent(picture.len(), now);
        // Too large only if something is wrong. The other side will ask for another.
        let pieces = video::split(number, picture).unwrap_or_default();
        let packets = pieces.iter().map(|piece| [&[SHOWS], &piece[..]].concat());
        line.leaving.show(packets.collect());
    }

    /// Says what this side does with pictures, which also means that it could.
    fn say_what_it_sees(&mut self) {
        let Some(line) = &self.line else { return };
        if self.talk.phase != Phase::Talking {
            return;
        }
        let flags = [
            (self.assembler.wants_key() && self.looks, WANTS_KEY),
            (self.looks, LOOKS),
            (self.films, FILMS),
        ];
        let flags = flags.iter().filter(|(on, _)| *on).map(|(_, flag)| flag);
        let number = self.assembler.seen.to_be_bytes();
        line.leaving
            .say([&[SEES][..], &number, &[flags.sum()]].concat());
    }

    fn look_around(&mut self, now: Instant) {
        self.talk.pass_time(now);
        if self.retry.is_some_and(|when| now >= when) {
            self.join();
        }
        let old = |line: &Line| now - line.since >= SUSPICIOUS;
        if self.talk.is_suspicious(now) && self.line.as_ref().is_some_and(old) {
            // It may be this line, dead without a sign. A new one costs little.
            if let Some(line) = self.line.take() {
                line.cutter.cut();
            }
            self.join();
        }
    }

    fn report(&mut self, event: Event) {
        (self.on_event)(&self.itself, event);
    }

    fn join(&mut self) {
        self.retry = None;
        self.attempt += 1;
        let (attempt, commands) = (self.attempt, self.itself.commands.clone());
        let (relay, room, side) = (self.relay.clone(), self.secret.room(), self.talk.side);
        let cipher = self.cipher.clone();
        thread::spawn(move || {
            let joined = line::join(&relay, room, side).map(|joined| {
                joined.map(|joined| {
                    let line = Line {
                        cutter: joined.writer.cutter(),
                        leaving: start_writing(joined.writer, cipher),
                        since: Instant::now(),
                        rate: joined.rate,
                    };
                    (joined.reader, line)
                })
            });
            let (reader, line) = match joined {
                Ok(Some((reader, line))) => (Some(reader), Ok(Some(line))),
                Ok(None) => (None, Ok(None)),
                Err(error) => (None, Err(error)),
            };
            let _ = commands.send(Command::Joined(attempt, line));
            if let Some(reader) = reader {
                let _ = read(reader, attempt, &commands);
                let _ = commands.send(Command::Ended(attempt));
            }
        });
    }

    /// Tells the other side what this one is doing, with a piece of sound if there is one.
    fn say(&mut self, voice: &[u8]) {
        let Some(line) = &self.line else { return };
        let says = self.talk.says();
        let rest = match says {
            WAITS if self.films => &[FILMS],
            _ => voice,
        };
        line.leaving.say([&[says], rest].concat());
    }

    /// The same for the end of the call, which waits for its turn instead of being lost.
    fn say_goodbye(&mut self) {
        if let Some(line) = &self.line {
            line.leaving.say_goodbye(vec![self.talk.says()]);
        }
    }

    fn tell(&mut self) {
        let now = Instant::now();
        let phase = self.talk.phase;
        let state = State {
            phase,
            weak: phase == Phase::Talking && self.talk.is_suspicious(now),
            talked: Duration::ZERO,
            films: self.other.map_or(self.announced, |other| other.films),
            sees: self.other.is_some(),
        };
        if self.told != state {
            self.told = state;
            let talked = self.talk.answered.map(|start| now - start);
            self.report(Event::Phase(State {
                talked: talked.unwrap_or_default(),
                ..state
            }));
        }
    }
}

/// Passes packets on until the line ends, or nobody wants them any more.
fn read(mut reader: line::Reader, attempt: u32, commands: &Sender<Command>) -> io::Result<()> {
    loop {
        let packet = reader.receive()?;
        if commands.send(Command::Packet(attempt, packet)).is_err() {
            return Ok(());
        }
    }
}

/// Writes what is put in the result until the [`Line`] is dropped.
fn start_writing(writer: line::Writer, cipher: Arc<Mutex<Cipher>>) -> Arc<Leaving> {
    let leaving = Arc::new(Leaving::default());
    let packets = leaving.clone();
    thread::spawn(move || {
        while let Some(packet) = packets.next() {
            // Encrypting never fails with a good key, and the call would end by itself.
            let sealed = lock(&cipher).seal(&packet);
            if sealed.is_ok_and(|packet| writer.write(&packet).is_err()) {
                writer.cutter().cut();
                return;
            }
        }
    });
    leaving
}

#[cfg(test)]
mod tests {
    use tacita_relay::files::Files;
    use tacita_relay::limits::{Clients, Limits};
    use tacita_relay::store::Store;
    use tacita_relay::tls::{RelayKey, TlsListener};
    use tokio::net::TcpListener;
    use tokio::runtime::Runtime;

    use super::*;

    fn seconds(seconds: u64) -> Duration {
        Duration::from_secs(seconds)
    }

    /// Two sides that hear each other at once.
    fn pair(now: Instant) -> (Talk, Talk) {
        (Talk::new(Side::Caller, now), Talk::new(Side::Callee, now))
    }

    fn exchange(caller: &mut Talk, callee: &mut Talk, now: Instant) {
        callee.hear(caller.says(), now);
        caller.hear(callee.says(), now);
    }

    fn talking(now: Instant) -> (Talk, Talk) {
        let (mut caller, mut callee) = pair(now);
        exchange(&mut caller, &mut callee, now);
        assert_eq!(
            (caller.phase, callee.phase),
            (Phase::Ringing, Phase::Ringing)
        );
        callee.answer(now);
        exchange(&mut caller, &mut callee, now);
        assert_eq!(
            (caller.phase, callee.phase),
            (Phase::Talking, Phase::Talking)
        );
        (caller, callee)
    }

    #[test]
    fn either_side_can_hang_up() {
        let now = Instant::now();
        let hung_up = Phase::Ended(Ending::HungUp);
        let (mut caller, mut callee) = talking(now);
        caller.hang_up();
        callee.hear(caller.says(), now);
        assert_eq!((caller.phase, callee.phase), (hung_up, hung_up));
        let (mut caller, mut callee) = talking(now);
        callee.hang_up();
        caller.hear(callee.says(), now);
        assert_eq!((caller.phase, callee.phase), (hung_up, hung_up));
        // It stays so, whatever arrives later.
        caller.hear(TALKS, now);
        caller.hear(BUSY, now);
        caller.hang_up();
        assert_eq!(caller.phase, hung_up);
    }

    #[test]
    fn before_an_answer_the_end_says_who_did_not_want_it() {
        let now = Instant::now();
        let ring = || {
            let (mut caller, mut callee) = pair(now);
            exchange(&mut caller, &mut callee, now);
            (caller, callee)
        };
        let (mut caller, mut callee) = ring();
        callee.hang_up();
        caller.hear(callee.says(), now);
        assert_eq!(callee.phase, Phase::Ended(Ending::Declined));
        assert_eq!(caller.phase, Phase::Ended(Ending::Declined));

        let (mut caller, mut callee) = ring();
        caller.hang_up();
        callee.hear(caller.says(), now);
        assert_eq!(callee.phase, Phase::Ended(Ending::Unanswered));
        assert_eq!(caller.phase, Phase::Ended(Ending::Unanswered));

        let (mut caller, mut callee) = ring();
        callee.end(Ending::Busy);
        caller.hear(callee.says(), now);
        assert_eq!(caller.phase, Phase::Ended(Ending::Busy));
    }

    #[test]
    fn nobody_can_answer_in_place_of_the_other() {
        let now = Instant::now();
        let (mut caller, mut callee) = pair(now);
        caller.answer(now);
        assert_eq!(caller.phase, Phase::Reaching);
        // A caller with a modified app wants to open the microphone.
        for says in [TALKS, DECLINED, BUSY, 99] {
            callee.hear(says, now);
            assert_eq!(callee.phase, Phase::Reaching);
        }
        callee.hear(WAITS, now);
        callee.hear(TALKS, now);
        assert_eq!(callee.phase, Phase::Ringing);
    }

    #[test]
    fn waiting_has_an_end() {
        let start = Instant::now();
        let after = |talk: &mut Talk, time| {
            talk.pass_time(start + time);
            talk.phase
        };
        let unanswered = Phase::Ended(Ending::Unanswered);
        let instant = Duration::from_millis(1);

        let (mut caller, mut callee) = pair(start);
        let last = RINGS_FOR - instant;
        assert_eq!(after(&mut caller, last), Phase::Reaching);
        assert_eq!(after(&mut caller, RINGS_FOR), unanswered);
        assert_eq!(after(&mut callee, LOOK_FOR - instant), Phase::Reaching);
        assert_eq!(after(&mut callee, LOOK_FOR), unanswered);

        // However long it rings on the other side.
        let (mut caller, mut callee) = pair(start);
        callee.hear(WAITS, start + seconds(5));
        caller.hear(WAITS, start + last);
        assert_eq!(after(&mut caller, last), Phase::Ringing);
        assert_eq!(after(&mut caller, RINGS_FOR), unanswered);
        let silence = seconds(5) + GONE_AFTER;
        assert_eq!(after(&mut callee, silence - instant), Phase::Ringing);
        assert_eq!(after(&mut callee, silence), unanswered);

        let (mut caller, mut callee) = talking(start);
        for talk in [&mut caller, &mut callee] {
            assert_eq!(after(talk, LOST_AFTER - instant), Phase::Talking);
            talk.hear(TALKS, start + seconds(20));
            assert_eq!(after(talk, LOST_AFTER), Phase::Talking);
            let end = after(talk, seconds(20) + LOST_AFTER);
            assert_eq!(end, Phase::Ended(Ending::Lost));
        }
    }

    #[test]
    fn silence_is_suspicious_only_if_someone_should_speak() {
        let start = Instant::now();
        let later = start + SUSPICIOUS;
        let (mut caller, mut callee) = pair(start);
        assert!(!caller.is_suspicious(later), "still alone");
        assert!(callee.is_suspicious(later));
        callee.hear(WAITS, start + seconds(1));
        assert!(!callee.is_suspicious(later));
        caller.hear(WAITS, start);
        assert!(caller.is_suspicious(later));
        assert!(!caller.is_suspicious(later - Duration::from_millis(1)));
    }

    #[test]
    fn an_empty_room_means_that_the_caller_gave_up_unless_they_were_there() {
        let now = Instant::now();
        let (_, mut callee) = pair(now);
        callee.find_nobody();
        assert_eq!(callee.phase, Phase::Ended(Ending::Unanswered));
        let (_, mut callee) = talking(now);
        callee.find_nobody();
        assert_eq!(callee.phase, Phase::Talking);
    }

    fn running(relay: RelayAddress, secret: CallSecret) -> Running {
        Running {
            cipher: Arc::new(Mutex::new(secret.cipher(Side::Caller).unwrap())),
            relay,
            secret,
            talk: Talk::new(Side::Caller, Instant::now()),
            films: false,
            looks: false,
            other: None,
            announced: false,
            assembler: Assembler::default(),
            told: State::new(Phase::Reaching),
            on_event: Box::new(|_, _| {}),
            itself: Call {
                commands: mpsc::channel().0,
                pace: Arc::new(Mutex::new(Pace::new(Instant::now()))),
            },
            attempt: 2,
            joined: true,
            line: None,
            retry: None,
        }
    }

    #[test]
    fn the_end_of_an_old_line_does_not_count() {
        let relay = RelayAddress::new([1; 32], "relay.example").unwrap();
        let mut running = running(relay, CallSecret::new().unwrap());
        // The relay closes the old one because the new one takes its place.
        running.obey(Command::Ended(1));
        running.obey(Command::Joined(1, Ok(None)));
        assert!(running.retry.is_none() && running.talk.phase == Phase::Reaching);
        running.obey(Command::Ended(2));
        assert!(running.retry.is_some());
    }

    #[test]
    fn a_silent_line_is_replaced() {
        let (_runtime, relay) = start_relay();
        let mut running = running(relay, CallSecret::new().unwrap());
        let room = running.secret.room();
        let line = line::join(&running.relay, room, Side::Caller).unwrap();
        let line::Joined {
            mut reader, writer, ..
        } = line.unwrap();
        let now = Instant::now();
        running.line = Some(Line {
            cutter: writer.cutter(),
            leaving: start_writing(writer, running.cipher.clone()),
            since: now,
            rate: None,
        });
        running.look_around(now + SUSPICIOUS);
        assert!(running.line.is_some(), "a caller who is alone hears nobody");
        running.talk.hear(WAITS, now);
        running.look_around(now + SUSPICIOUS / 2);
        assert!(running.line.is_some());
        running.look_around(now + SUSPICIOUS);
        assert!(running.line.is_none() && running.attempt == 3);
        assert!(reader.receive().is_err());
    }

    #[test]
    fn pictures_are_only_for_those_who_talk_and_look() {
        let (_runtime, relay) = start_relay();
        let secret = CallSecret::new().unwrap();
        let mut other = secret.cipher(Side::Callee).unwrap();
        let mut running = running(relay, secret);
        let room = running.secret.room();
        let line = line::join(&running.relay, room, Side::Caller).unwrap();
        // Nothing leaves, to see what would.
        let leaving = Arc::new(Leaving::default());
        running.line = Some(Line {
            cutter: line.unwrap().writer.cutter(),
            leaving: leaving.clone(),
            since: Instant::now(),
            rate: None,
        });
        let said = || std::mem::take(&mut lock(&leaving.packets).voice);
        let shown = || std::mem::take(&mut lock(&leaving.packets).pictures).len();
        let mut hear = |running: &mut Running, packet: &[u8]| {
            running.obey(Command::Packet(2, other.seal(packet).unwrap()))
        };
        let piece = |number, picture: &[u8], index: usize| {
            [&[SHOWS], &video::split(number, picture).unwrap()[index][..]].concat()
        };
        let mut key = vec![0x10, 0, 0, 0x9d, 1, 0x2a, 9, 0, 9, 0];
        key.resize(3000, 1);

        // It rings.
        let sees = [SEES, 0, 0, 0, 0, FILMS | LOOKS];
        hear(&mut running, &[WAITS]);
        hear(&mut running, &sees);
        running.tell();
        assert!(!running.told.sees && !running.told.films);
        running.films = true;
        running.obey(Command::Picture(key.clone()));
        running.say_what_it_sees();
        assert_eq!((said().len(), shown()), (0, 0));

        hear(&mut running, &[TALKS]);
        running.tell();
        assert!(!running.told.sees, "it has not said so");
        hear(&mut running, &sees);
        running.tell();
        assert!(running.told.sees && running.told.films);
        running.obey(Command::Picture(key.clone()));
        assert_eq!(shown(), 3);
        assert!(running.obey(Command::Film(false)));
        running.obey(Command::Picture(key.clone()));
        assert_eq!(shown(), 0);

        // Nobody looks here.
        assert!(!hear(&mut running, &piece(1, &key[..100], 0)));
        running.say_what_it_sees();
        assert_eq!(said(), [[SEES, 0, 0, 0, 0, 0]]);
        assert!(running.obey(Command::Look(true)));
        running.say_what_it_sees();
        assert_eq!(said(), [[SEES, 0, 0, 0, 0, LOOKS | WANTS_KEY]]);
        // An answer to each picture, and not to its pieces.
        for (index, answers) in [(0, false), (1, false), (2, true)] {
            assert_eq!(hear(&mut running, &piece(2, &key, index)), answers);
        }
        running.say_what_it_sees();
        assert_eq!(said(), [[SEES, 0, 0, 0, 2, LOOKS]]);
        // A loss is noticed with the next.
        for (index, answers) in [(0, false), (2, false)] {
            assert_eq!(hear(&mut running, &piece(3, &key, index)), answers);
        }
        assert!(hear(&mut running, &piece(4, &[1; 100], 0)));
        assert!(!hear(&mut running, &piece(5, &key, 1)));
        running.say_what_it_sees();
        assert_eq!(said(), [[SEES, 0, 0, 0, 4, LOOKS | WANTS_KEY]]);
    }

    #[test]
    fn the_voice_goes_before_the_pictures() {
        let leaving = Leaving::default();
        leaving.show(vec![vec![1], vec![2]]);
        leaving.say(vec![3]);
        assert_eq!(leaving.next(), Some(vec![3]));
        assert_eq!(leaving.next(), Some(vec![1]));
        // What cannot leave in time is not worth sending, but never part of a picture.
        leaving.show(vec![vec![4]; WAITING_PICTURES]);
        leaving.show(vec![vec![5]; WAITING_PICTURES - 1]);
        for _ in 0..=WAITING {
            leaving.say(vec![6]);
        }
        leaving.say_goodbye(vec![7]);
        lock(&leaving.packets).ended = true;
        for _ in 0..WAITING {
            assert_eq!(leaving.next(), Some(vec![6]));
        }
        assert_eq!(leaving.next(), Some(vec![7]));
        assert_eq!(leaving.next(), None, "pictures are not waited for");
        assert_eq!(lock(&leaving.packets).pictures.len(), WAITING_PICTURES);
    }

    /// Runs a relay until the returned runtime is dropped.
    fn start_relay() -> (Runtime, RelayAddress) {
        let runtime = Runtime::new().unwrap();
        let tcp = runtime.block_on(TcpListener::bind("127.0.0.1:0")).unwrap();
        let host = tcp.local_addr().unwrap().to_string();
        let (key, clients) = (
            RelayKey::generate().unwrap(),
            Clients::new(Limits::default()),
        );
        let app = tacita_relay::app(Store::in_memory(), Files::in_memory(), clients.clone());
        let listener = TlsListener::new(tcp, &key, clients).unwrap();
        runtime.spawn(tacita_relay::serve(listener, app));
        (runtime, RelayAddress::new(key.public(), &host).unwrap())
    }

    #[test]
    fn nothing_is_heard_before_an_answer_even_by_a_modified_caller() {
        let (_runtime, relay) = start_relay();
        let secret = CallSecret::new().unwrap();
        // The caller writes whatever it wants.
        let mut cipher = secret.cipher(Side::Caller).unwrap();
        let line = line::join(&relay, secret.room(), Side::Caller).unwrap();
        let line::Joined {
            mut reader, writer, ..
        } = line.unwrap();
        let (sender, events) = mpsc::channel();
        let callee = Call::start(relay, secret, Side::Callee, false, move |_, event| {
            let _ = sender.send(event);
        });
        let callee = callee.unwrap();
        let mut hear = |cipher: &mut Cipher| cipher.open(&reader.receive().unwrap()).unwrap().1;
        assert_eq!(hear(&mut cipher), [WAITS]);

        let picture = video::split(1, &[0x10, 0, 0, 0x9d, 1, 0x2a, 9, 0, 9, 0]).unwrap();
        let shows = [&[SHOWS], &picture[0][..]].concat();
        callee.look(true);
        for says in [&[WAITS][..], b"\x01too early", &shows] {
            writer.write(&cipher.seal(says).unwrap()).unwrap();
        }
        let ringing = |event| matches!(event, Event::Phase(state) if state.phase == Phase::Ringing);
        assert!(events.iter().any(ringing));
        callee.speak(b"private".to_vec());
        // Told again after a second: by now it has read everything.
        assert_eq!(hear(&mut cipher), [WAITS]);
        assert_eq!(hear(&mut cipher), [WAITS]);
        callee.answer();
        callee.speak(b"hello".to_vec());
        assert_eq!(hear(&mut cipher), [TALKS]);
        let flags = LOOKS | WANTS_KEY;
        assert_eq!(hear(&mut cipher), [SEES, 0, 0, 0, 0, flags]);
        assert_eq!(hear(&mut cipher), b"\x01hello");
        for says in [&[TALKS][..], b"\x01hi"] {
            writer.write(&cipher.seal(says).unwrap()).unwrap();
        }
        let voice = events.iter().find_map(|event| match event {
            Event::Voice(_, voice) => Some(voice),
            Event::Picture(_) => panic!("nobody had answered"),
            _ => None,
        });
        assert_eq!(voice.unwrap(), b"hi");

        // Each picture is answered at once, not when it is time to repeat.
        let start = Instant::now();
        for number in 1..=6 {
            let picture = video::split(number, &[0x10, 0, 0, 0x9d, 1, 0x2a, 9, 0, 9, 0]);
            let shows = [&[SHOWS], &picture.unwrap()[0][..]].concat();
            writer.write(&cipher.seal(&shows).unwrap()).unwrap();
            let answer = [&[SEES][..], &number.to_be_bytes(), &[LOOKS]].concat();
            while hear(&mut cipher) != answer {}
        }
        assert!(start.elapsed() < seconds(3));
    }
}
