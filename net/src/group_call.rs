//! A call in a group. See ADR 0031, and ADR 0034 for the cameras.
//!
//! As in [`crate::call`], [`Gathering`] holds the rules and knows nothing of threads or
//! networks, and [`GroupCall`] runs them. There is no caller and no callee: whoever is in
//! the room is in the call, everyone can leave, and it lasts until nobody is there.

use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use tacita_core::address::RelayAddress;
use tacita_core::call::RoomId;
use tacita_core::device::Identity;
use tacita_core::group_call::{GroupCipher, GroupKey, Tag};

use crate::call::{Ending, Phase};
use crate::camera::{self, Attention, Filming, SeatId, Watching};
use crate::line::{self, Place};
use crate::link::{self, Happened, Line, lock};
use crate::relay::Error;
use crate::video::{Order, Pace, Picture};

/// How long the phone rings.
const RINGS_FOR: Duration = Duration::from_secs(45);
/// How long to look for someone in the room before deciding that nobody is.
const LOOK_FOR: Duration = Duration::from_secs(10);
/// Whoever is silent for longer has gone.
const GONE_AFTER: Duration = Duration::from_secs(10);
/// How long one can be without the relay.
const LOST_AFTER: Duration = Duration::from_secs(30);
/// How long one can be alone. A microphone that is on is easy to forget.
const ALONE_FOR: Duration = Duration::from_secs(5 * 60);
/// How often to say that this device is here.
const REPEAT: Duration = Duration::from_secs(1);
/// How often to say nothing while it rings: the relay sends away those who are silent.
const STAY: Duration = Duration::from_secs(10);
/// If nobody has been heard for so long, the line may be dead without a sign.
const SUSPICIOUS: Duration = Duration::from_secs(4);
/// Between two attempts to join.
const RETRY: Duration = Duration::from_secs(1);
/// How often to look at the clock.
const TICK: Duration = Duration::from_millis(200);
/// By then everyone has seen a change of the group.
const SEEN_BY_ALL: Duration = Duration::from_secs(30);

/// The first byte of a packet. Followed by [`MUTED`] and [`FILMS`], and by the room of the
/// camera if there is one.
const HERE: u8 = 0;
/// Followed by the number of the first of two pieces of sound, and by both. In pairs because
/// each packet carries a signature.
const TALKS: u8 = 1;
const LEAVES: u8 = 2;

const MUTED: u8 = 1;
const FILMS: u8 = 2;

/// How a device gets into a call.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Entrance {
    /// It is the first.
    Start,
    /// Its owner has chosen to enter one that is going on.
    Join,
    /// Someone has started one: if they are still there, ask the owner.
    Ring,
}

/// Someone else in the call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Attendee {
    pub tag: Tag,
    pub who: Identity,
    pub muted: bool,
    /// Their camera is on.
    pub films: bool,
    /// This device looks at it, but the network is too slow for it now.
    pub paused: bool,
}

/// What someone says of themselves.
#[derive(Clone)]
struct Presence {
    tag: Tag,
    who: Identity,
    muted: bool,
    /// Where their camera can be seen, if it is on.
    camera: Option<RoomId>,
}

struct Person {
    presence: Presence,
    heard: Instant,
}

/// The rules of a call, seen by one of those in it.
struct Gathering {
    entrance: Entrance,
    phase: Phase,
    started: Instant,
    entered: Option<Instant>,
    people: Vec<Person>,
    /// Since when nobody else is there.
    alone: Instant,
    /// Since when the relay is missing.
    cut: Option<Instant>,
}

impl Gathering {
    fn new(entrance: Entrance, now: Instant) -> Self {
        Self {
            entrance,
            phase: Phase::Reaching,
            started: now,
            entered: None,
            people: Vec::new(),
            alone: now,
            cut: Some(now),
        }
    }

    fn end(&mut self, ending: Ending) {
        if !matches!(self.phase, Phase::Ended(_)) {
            self.phase = Phase::Ended(ending);
        }
    }

    /// The relay has let this device into the room.
    fn arrive(&mut self, now: Instant) {
        self.cut = None;
        if self.entrance != Entrance::Ring {
            self.enter(now);
        }
    }

    fn enter(&mut self, now: Instant) {
        if matches!(self.phase, Phase::Reaching | Phase::Ringing) {
            self.phase = Phase::Talking;
            self.entered = Some(now);
            self.alone = now;
        }
    }

    fn answer(&mut self, now: Instant) {
        if self.phase == Phase::Ringing {
            self.enter(now);
        }
    }

    /// Someone says that they are there. Returns whether it is news.
    fn meet(&mut self, presence: Presence, now: Instant) -> bool {
        if self.phase == Phase::Reaching {
            self.phase = Phase::Ringing;
        }
        if let Some(person) = self.find(presence.tag) {
            *person = Person {
                presence,
                heard: now,
            };
            return false;
        }
        // Their program has started again.
        (self.people).retain(|person| person.presence.who != presence.who);
        let heard = now;
        self.people.push(Person { presence, heard });
        self.people.sort_by_key(|person| person.presence.tag);
        true
    }

    /// Where the camera of someone can be seen, if it is on.
    fn camera(&self, tag: Tag) -> Option<RoomId> {
        let mut people = self.people.iter();
        people.find(|it| it.presence.tag == tag)?.presence.camera
    }

    fn cameras(&self) -> impl Iterator<Item = Tag> {
        let on = self.people.iter().filter(|it| it.presence.camera.is_some());
        on.map(|person| person.presence.tag)
    }

    fn find(&mut self, tag: Tag) -> Option<&mut Person> {
        let mut people = self.people.iter_mut();
        people.find(|person| person.presence.tag == tag)
    }

    fn lose(&mut self, tag: Tag, now: Instant) {
        self.keep(now, |person| person.presence.tag != tag);
    }

    fn keep(&mut self, now: Instant, stays: impl Fn(&Person) -> bool) {
        let before = self.people.len();
        self.people.retain(stays);
        if self.people.is_empty() && before > 0 {
            self.alone = now;
            if self.phase == Phase::Ringing {
                self.end(Ending::Unanswered);
            }
        }
    }

    fn hang_up(&mut self) {
        self.end(match self.phase {
            Phase::Talking => Ending::HungUp,
            _ if self.entrance == Entrance::Ring => Ending::Declined,
            _ => Ending::Unanswered,
        });
    }

    fn pass_time(&mut self, now: Instant) {
        self.keep(now, |person| now - person.heard < GONE_AFTER);
        let alone = self.people.is_empty() && now - self.alone >= ALONE_FOR;
        let lost = self.cut.is_some_and(|since| now - since >= LOST_AFTER);
        match self.phase {
            Phase::Talking if lost => self.end(Ending::Lost),
            Phase::Talking if alone => self.end(Ending::HungUp),
            Phase::Ringing if now - self.started >= RINGS_FOR => self.end(Ending::Unanswered),
            Phase::Reaching if now - self.started >= LOOK_FOR => self.end(Ending::Unanswered),
            _ => {}
        }
    }

    fn is_suspicious(&self, now: Instant) -> bool {
        let last = self.people.iter().map(|person| person.heard).max();
        last.is_some_and(|heard| now - heard >= SUSPICIOUS)
    }

    fn state(&self, now: Instant) -> State {
        let entered = self.entered.map(|since| now - since);
        let people = self.people.iter().map(|person| &person.presence);
        let people = people.map(|person| Attendee {
            tag: person.tag,
            who: person.who.clone(),
            muted: person.muted,
            films: person.camera.is_some(),
            paused: false,
        });
        State {
            phase: self.phase,
            weak: self.phase == Phase::Talking && (self.cut.is_some() || self.is_suspicious(now)),
            talked: entered.unwrap_or_default(),
            people: people.collect(),
            no_camera: None,
        }
    }
}

/// How a call is going.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct State {
    /// [`Phase::Talking`] also if nobody else is there yet.
    pub phase: Phase,
    /// The relay, or everyone, has not been heard for a while.
    pub weak: bool,
    /// How long this device has been there.
    pub talked: Duration,
    /// The others.
    pub people: Vec<Attendee>,
    /// Why this device cannot show anything now.
    pub no_camera: Option<NoCamera>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoCamera {
    /// Too many are on: see [`camera::MOST`].
    TooMany,
    /// The relay does not know what cameras are.
    OldRelay,
}

/// What happens in a call.
pub enum Event {
    /// This device is in the room: only now the others can be told. Once.
    Joined,
    /// After [`Phase::Ended`] nothing more follows.
    Changed(State),
    /// Sound from someone, with a number that grows. Some may be missing.
    Voice(Tag, u64, Vec<u8>),
    /// What the camera of someone sees.
    Picture(Tag, Picture),
    /// Why it has [`Ending::Failed`]. Comes before that.
    Failed(Error),
}

enum Command {
    Answer,
    HangUp,
    Leave,
    Voice(Vec<u8>),
    Mute(bool),
    Renew(GroupKey),
    Film(bool),
    /// A picture of this device's camera.
    Picture(Vec<u8>),
    Look(Tag, bool),
    StartAgain(Tag),
    /// From the line with this number, for the place in the room of a camera.
    Camera(SeatId, u32, Happened),
    /// From the line with this number.
    Line(u32, Happened),
}

/// A call that is running. Copies are of the same call.
#[derive(Clone)]
pub struct GroupCall {
    commands: Sender<Command>,
    pace: Arc<Mutex<Pace>>,
}

impl GroupCall {
    fn new(commands: Sender<Command>) -> Self {
        let pace = Arc::new(Mutex::new(Pace::new(Instant::now())));
        Self { commands, pace }
    }

    /// Enters a call. `on_event` is called from the thread of the call, with the call
    /// itself: what takes time holds it up.
    pub fn start(
        relay: RelayAddress,
        room: RoomId,
        cipher: GroupCipher,
        entrance: Entrance,
        on_event: impl FnMut(&Self, Event) + Send + 'static,
    ) -> tacita_core::Result<Self> {
        let (commands, arriving) = mpsc::channel();
        let call = Self::new(commands);
        let on_event = Box::new(on_event);
        let running = Running::new(relay, room, cipher, entrance, on_event, call.clone())?;
        thread::spawn(move || running.run(&arriving));
        Ok(call)
    }

    // If the call has ended nobody listens, and that is fine.

    pub fn answer(&self) {
        let _ = self.commands.send(Command::Answer);
    }

    /// Leaves the call, or does not enter it. The others go on.
    pub fn hang_up(&self) {
        let _ = self.commands.send(Command::HangUp);
    }

    /// Leaves the call, because this device is in another. No event follows.
    pub fn leave(&self) {
        let _ = self.commands.send(Command::Leave);
    }

    /// Sends a piece of sound to all. It is lost if this device has not entered yet.
    pub fn speak(&self, voice: Vec<u8>) {
        let _ = self.commands.send(Command::Voice(voice));
    }

    /// Tells the others that they should not wait for this device to speak. The silence
    /// must come from whoever records.
    pub fn mute(&self, muted: bool) {
        let _ = self.commands.send(Command::Mute(muted));
    }

    /// Shows to the others what this device's camera sees, or no longer does. It has effect
    /// when it enters.
    pub fn film(&self, on: bool) {
        let _ = self.commands.send(Command::Film(on));
    }

    /// See [`Call::next_picture`](crate::call::Call::next_picture).
    pub fn next_picture(&self) -> Option<Order> {
        lock(&self.pace).next(Instant::now())
    }

    /// Sends a picture in VP8.
    pub fn show(&self, picture: Vec<u8>) {
        let _ = self.commands.send(Command::Picture(picture));
    }

    /// Says whether anybody looks at the camera of someone. Without, nothing arrives from it.
    /// If the network is slow, the first to be asked for are the last to be given up.
    pub fn look(&self, at: Tag, on: bool) {
        let _ = self.commands.send(Command::Look(at, on));
    }

    /// The pictures of someone could not be shown: asks for one that stands alone.
    pub fn start_again(&self, from: Tag) {
        let _ = self.commands.send(Command::StartAgain(from));
    }

    /// The group has changed.
    pub fn renew(&self, key: GroupKey) {
        let _ = self.commands.send(Command::Renew(key));
    }
}

/// Whether anyone is in this room.
pub fn is_open(relay: &RelayAddress, room: RoomId) -> Result<bool, Error> {
    let seat = RoomId::new().map_err(|_| Error::Malformed)?.to_bytes();
    let create = false;
    Ok(line::join(relay, room, Place::Group { seat, create })?.is_some())
}

type OnEvent = Box<dyn FnMut(&GroupCall, Event) + Send>;

struct Running {
    relay: RelayAddress,
    room: RoomId,
    seat: [u8; 16],
    cipher: Arc<Mutex<GroupCipher>>,
    gathering: Gathering,
    muted: bool,
    /// Whether this device's camera is on.
    films: bool,
    filming: Option<Filming>,
    /// The relay does not know what cameras are.
    old_relay: bool,
    attention: Attention,
    watching: Vec<Watching>,
    /// A piece of sound that waits for the next.
    half: Option<Vec<u8>>,
    /// How many have left.
    spoken: u32,
    /// The state of the last event, except for the time.
    told: Option<State>,
    on_event: OnEvent,
    itself: GroupCall,
    /// Grows with each line. What comes from the old ones does not count.
    attempt: u32,
    joined: bool,
    line: Option<Line>,
    /// When to join again.
    retry: Option<Instant>,
    /// When the group has changed.
    renewed: Option<Instant>,
}

impl Running {
    fn new(
        relay: RelayAddress,
        room: RoomId,
        cipher: GroupCipher,
        entrance: Entrance,
        on_event: OnEvent,
        itself: GroupCall,
    ) -> tacita_core::Result<Self> {
        Ok(Self {
            relay,
            room,
            seat: RoomId::new()?.to_bytes(),
            cipher: Arc::new(Mutex::new(cipher)),
            gathering: Gathering::new(entrance, Instant::now()),
            muted: false,
            films: false,
            filming: None,
            old_relay: false,
            attention: Attention::new(Instant::now()),
            watching: Vec::new(),
            half: None,
            spoken: 0,
            told: None,
            on_event,
            itself,
            attempt: 0,
            joined: false,
            line: None,
            retry: None,
            renewed: None,
        })
    }

    fn run(mut self, arriving: &Receiver<Command>) {
        self.join();
        let mut looked = Instant::now();
        let mut said = Instant::now();
        loop {
            let news = match arriving.recv_timeout(TICK.saturating_sub(looked.elapsed())) {
                Ok(Command::Leave) => {
                    self.say_goodbye();
                    return;
                }
                Ok(command) => self.obey(command, Instant::now()),
                Err(RecvTimeoutError::Timeout) => false,
                // Impossible while this holds a sender.
                Err(RecvTimeoutError::Disconnected) => return,
            };
            // Also if packets never stop coming.
            if looked.elapsed() >= TICK {
                looked = Instant::now();
                self.look_around(looked);
            }
            let news = self.settle_cameras(Instant::now()) || news;
            self.tell();
            let every = match self.gathering.phase {
                Phase::Ended(_) => return self.say_goodbye(),
                Phase::Talking => REPEAT,
                Phase::Reaching | Phase::Ringing => STAY,
            };
            if news || said.elapsed() >= every {
                self.say_here();
                said = Instant::now();
            }
        }
    }

    /// Returns whether the others should know at once that this device is here.
    fn obey(&mut self, command: Command, now: Instant) -> bool {
        match command {
            Command::Answer => {
                self.gathering.answer(now);
                return true;
            }
            Command::HangUp => self.gathering.hang_up(),
            Command::Voice(voice) => self.speak(voice),
            Command::Mute(muted) => return std::mem::replace(&mut self.muted, muted) != muted,
            Command::Renew(key) => {
                self.filming.iter().for_each(|it| it.renew(&key));
                self.watching.iter().for_each(|it| it.renew(&key));
                let removed = lock(&self.cipher).renew(key);
                for tag in removed {
                    self.gathering.lose(tag, now);
                }
                self.renewed = Some(now);
                return true;
            }
            Command::Line(attempt, happened) if attempt == self.attempt => match happened {
                Happened::Joined(line) => return self.joined(line, now),
                Happened::Packet(packet) => return self.hear(&packet, now),
                Happened::Ended => {
                    self.line = None;
                    self.gathering.cut = Some(now);
                    self.retry = Some(now + RETRY);
                }
            },
            Command::Film(on) => {
                self.films = on;
                // Whoever tries again may have another relay by then.
                self.old_relay &= on;
            }
            Command::Picture(picture) => {
                if let Some(filming) = &self.filming {
                    filming.show(&picture, now);
                }
            }
            Command::Look(tag, on) => self.attention.look(tag, on),
            Command::StartAgain(tag) => {
                let mut watching = self.watching.iter_mut();
                if let Some(camera) = watching.find(|it| it.owner == tag) {
                    camera.start_again();
                }
            }
            Command::Camera(seat, attempt, happened) => {
                self.follow_camera(seat, attempt, happened, now);
            }
            // From a line that does not count any more.
            Command::Line(_, Happened::Joined(Ok(Some(line)))) => line.cutter.cut(),
            Command::Line(..) | Command::Leave => {}
        }
        false
    }

    /// Returns the same as [`Running::obey`].
    fn joined(&mut self, line: Result<Option<Line>, Error>, now: Instant) -> bool {
        match line {
            Ok(Some(line)) => {
                self.line = Some(line);
                self.gathering.arrive(now);
                if !std::mem::replace(&mut self.joined, true) {
                    self.report(Event::Joined);
                }
                return true;
            }
            Ok(None) => self.gathering.end(Ending::Unanswered),
            // For others it is not worth insisting: the phone would ring for no reason.
            Err(error) if !self.joined && self.gathering.entrance != Entrance::Ring => {
                self.report(Event::Failed(error));
                self.gathering.end(Ending::Failed);
            }
            Err(_) => self.retry = Some(now + RETRY),
        }
        false
    }

    /// The same.
    fn hear(&mut self, packet: &[u8], now: Instant) -> bool {
        // Anything else did not come from a member of the group.
        let opened = lock(&self.cipher).open(packet);
        let Ok(opened) = opened else { return false };
        let (tag, who) = (opened.from, opened.who);
        match opened.payload.split_first() {
            Some((&HERE, rest)) => {
                let (&flags, rest) = rest.split_first().unwrap_or((&0, &[]));
                let camera = rest.first_chunk().filter(|_| flags & FILMS != 0);
                let presence = Presence {
                    tag,
                    who,
                    muted: flags & MUTED != 0,
                    camera: camera.map(|room| RoomId::from_bytes(*room)),
                };
                // Whoever has just arrived does not know this device either.
                return self.gathering.meet(presence, now);
            }
            Some((&TALKS, rest)) => {
                let Some(person) = self.gathering.find(tag) else {
                    return false;
                };
                person.heard = now;
                if self.gathering.phase == Phase::Talking
                    && let Some((number, voices)) = rest.split_first_chunk()
                    && !voices.is_empty()
                {
                    let number = u64::from(u32::from_be_bytes(*number));
                    let (first, second) = voices.split_at(voices.len() / 2);
                    for (number, voice) in [(number, first), (number + 1, second)] {
                        self.report(Event::Voice(tag, number, voice.to_vec()));
                    }
                }
            }
            Some((&LEAVES, _)) => {
                lock(&self.cipher).forget(tag);
                self.gathering.lose(tag, now);
            }
            // From a later version.
            _ => {}
        }
        false
    }

    fn speak(&mut self, voice: Vec<u8>) {
        if self.gathering.phase != Phase::Talking {
            return;
        }
        // Two of different sizes could not be told apart.
        let Some(first) = self.half.take().filter(|half| half.len() == voice.len()) else {
            self.half = Some(voice);
            return;
        };
        let number = self.spoken.to_be_bytes();
        self.spoken = self.spoken.wrapping_add(2);
        self.say([&[TALKS][..], &number, &first, &voice].concat());
    }

    fn say(&self, packet: Vec<u8>) {
        if let Some(line) = &self.line {
            line.leaving.say(packet);
        }
    }

    /// Those who have not entered stay silent, and the others do not see them.
    fn say_here(&self) {
        self.say(match self.gathering.phase {
            Phase::Talking => {
                let camera = self.filming.as_ref().filter(|filming| filming.open);
                let camera = camera.map(|filming| filming.room().to_bytes());
                let mut packet = vec![HERE, u8::from(self.muted) * MUTED];
                if let Some(camera) = camera {
                    packet[1] |= FILMS;
                    packet.extend(camera);
                }
                packet
            }
            _ => Vec::new(),
        });
    }

    fn say_goodbye(&self) {
        if let Some(line) = &self.line
            && self.gathering.entered.is_some()
        {
            line.leaving.insist(vec![LEAVES]);
        }
    }

    fn tell_camera(&self) -> impl camera::Tell {
        let commands = self.itself.commands.clone();
        move |seat, attempt, happened| {
            let command = Command::Camera(seat, attempt, happened);
            commands.send(command).is_ok()
        }
    }

    fn follow_camera(&mut self, seat: SeatId, attempt: u32, happened: Happened, now: Instant) {
        if let Some(filming) = self.filming.as_mut().filter(|it| it.seat() == seat) {
            if filming.obey(attempt, happened, now).is_err() {
                self.old_relay = true;
            }
            return;
        }
        let mut watching = self.watching.iter_mut();
        if let Some(camera) = watching.find(|it| it.seat() == seat) {
            let owner = camera.owner;
            if let Some(picture) = camera.obey(attempt, happened, now) {
                self.report(Event::Picture(owner, picture));
            }
        } else if let Happened::Joined(Ok(Some(line))) = happened {
            // It has been closed in the meantime.
            line.cutter.cut();
        }
    }

    /// Why this device cannot film, whether it wants to or not.
    fn no_camera(&self) -> Option<NoCamera> {
        if self.old_relay {
            return Some(NoCamera::OldRelay);
        }
        let ours = lock(&self.cipher).tag();
        // If the last ones have started together, all agree on who gives up.
        let before = |tag: &Tag| self.filming.is_none() || *tag < ours;
        let others = self.gathering.cameras().filter(before).count();
        (others >= camera::MOST).then_some(NoCamera::TooMany)
    }

    /// Opens and closes the rooms of the cameras, as things are now. Returns whether the
    /// others should know at once.
    fn settle_cameras(&mut self, now: Instant) -> bool {
        let talking = self.gathering.phase == Phase::Talking;
        let shown = self.filming.as_ref().is_some_and(|it| it.open);
        let films = talking && self.films && self.no_camera().is_none();
        if !films {
            self.filming = None;
        } else if self.filming.is_none() {
            let pace = self.itself.pace.clone();
            let (relay, tell) = (self.relay.clone(), self.tell_camera());
            let filming = Filming::new(relay, &lock(&self.cipher), pace, now, tell);
            // It fails only without random numbers. It tries again.
            self.filming = filming.ok();
        }

        let (attention, gathering) = (&self.attention, &self.gathering);
        let on = |tag| gathering.camera(tag).is_some();
        let watches = |tag| talking && attention.watches(tag, on);
        (self.watching)
            .retain(|it| watches(it.owner) && gathering.camera(it.owner) == Some(it.room()));
        let known: Vec<_> = self.watching.iter().map(|it| it.owner).collect();
        let new = gathering.cameras().filter(|tag| !known.contains(tag));
        let new: Vec<_> = (new.filter(|tag| watches(*tag)))
            .filter_map(|tag| Some((tag, gathering.camera(tag)?)))
            .collect();
        for camera in new {
            let (relay, tell) = (self.relay.clone(), self.tell_camera());
            let watching = Watching::new(relay, &lock(&self.cipher), camera, now, tell);
            self.watching.extend(watching.ok());
        }
        shown != self.filming.as_ref().is_some_and(|it| it.open)
    }

    fn look_at_cameras(&mut self, now: Instant) {
        let tell = self.tell_camera();
        let cameras = self.gathering.cameras().count() + 1;
        if let Some(filming) = &mut self.filming {
            filming.pass_time(cameras, now, tell.clone());
        }
        for camera in &mut self.watching {
            camera.pass_time(now, tell.clone());
        }
        let late = self.watching.iter().all(|it| it.is_late(now));
        (self.attention).pass_time(late, self.watching.len(), now);
    }

    fn look_around(&mut self, now: Instant) {
        self.gathering.pass_time(now);
        self.look_at_cameras(now);
        if (self.renewed).is_some_and(|when| now - when >= SEEN_BY_ALL) {
            self.renewed = None;
            lock(&self.cipher).forget_previous();
            self.filming.iter().for_each(Filming::forget_previous);
            self.watching.iter().for_each(Watching::forget_previous);
        }
        if self.retry.is_some_and(|when| now >= when) {
            self.join();
        }
        let old = |line: &Line| now - line.since >= SUSPICIOUS;
        if self.gathering.is_suspicious(now) && self.line.as_ref().is_some_and(old) {
            // A new line costs little.
            if let Some(line) = self.line.take() {
                line.cutter.cut();
            }
            self.gathering.cut = Some(now);
            self.join();
        }
    }

    fn join(&mut self) {
        self.retry = None;
        self.attempt += 1;
        let (attempt, commands) = (self.attempt, self.itself.commands.clone());
        let (relay, room, seat) = (self.relay.clone(), self.room, self.seat);
        // If the relay was the one to go, somebody must open the room again.
        let create = self.gathering.entrance == Entrance::Start || self.gathering.entered.is_some();
        let cipher = self.cipher.clone();
        let seal = move |packet: &[u8]| match packet.first() {
            Some(&says) => lock(&cipher).seal(packet, says == HERE).ok(),
            None => Some(Vec::new()),
        };
        link::join(
            move || line::join(&relay, room, Place::Group { seat, create }),
            seal,
            move |happened| commands.send(Command::Line(attempt, happened)).is_ok(),
        );
    }

    fn report(&mut self, event: Event) {
        (self.on_event)(&self.itself, event);
    }

    fn tell(&mut self) {
        let mut state = self.gathering.state(Instant::now());
        for person in &mut state.people {
            let watched = self.watching.iter().any(|it| it.owner == person.tag);
            person.paused = person.films && !watched && self.attention.wants(person.tag);
        }
        state.no_camera = self.no_camera();
        let timeless = State {
            talked: Duration::ZERO,
            ..state.clone()
        };
        if self.told.as_ref() != Some(&timeless) {
            self.told = Some(timeless);
            self.report(Event::Changed(state));
        }
    }
}

#[cfg(test)]
mod tests {
    use tacita_core::client::Client;
    use tacita_core::store::Store;

    use super::*;

    fn seconds(seconds: u64) -> Duration {
        Duration::from_secs(seconds)
    }

    /// Someone with a tag and an identity of their own.
    fn someone() -> Presence {
        let mut client = Client::open(Store::in_memory().unwrap()).unwrap();
        let relay = RelayAddress::new([1; 32], "relay.example").unwrap();
        client.create_group(&relay, "x", "x").unwrap();
        let group = client.chats().unwrap()[0].conversation.clone().unwrap();
        let room = RoomId::new().unwrap();
        let (_, cipher) = client.enter_group_call(&group, room).unwrap();
        Presence {
            tag: cipher.tag(),
            who: client.identity().unwrap(),
            muted: false,
            camera: None,
        }
    }

    fn talking(now: Instant) -> Gathering {
        let mut gathering = Gathering::new(Entrance::Start, now);
        gathering.arrive(now);
        assert_eq!(gathering.phase, Phase::Talking);
        gathering
    }

    fn after(gathering: &mut Gathering, now: Instant) -> Phase {
        gathering.pass_time(now);
        gathering.phase
    }

    const INSTANT: Duration = Duration::from_millis(1);
    const UNANSWERED: Phase = Phase::Ended(Ending::Unanswered);

    #[test]
    fn it_rings_only_while_someone_is_there() {
        let start = Instant::now();
        let mut gathering = Gathering::new(Entrance::Ring, start);
        gathering.answer(start);
        gathering.arrive(start);
        assert_eq!(
            after(&mut gathering, start + LOOK_FOR - INSTANT),
            Phase::Reaching
        );
        let (alice, bob) = (someone(), someone());
        assert!(gathering.meet(alice.clone(), start));
        assert_eq!(gathering.phase, Phase::Ringing);
        assert!(gathering.meet(bob.clone(), start));
        gathering.lose(alice.tag, start);
        assert_eq!(gathering.phase, Phase::Ringing);
        gathering.lose(bob.tag, start);
        assert_eq!(gathering.phase, UNANSWERED);

        let mut nobody = Gathering::new(Entrance::Ring, start);
        assert_eq!(after(&mut nobody, start + LOOK_FOR), UNANSWERED);

        let mut ignored = Gathering::new(Entrance::Ring, start);
        for second in 0..45 {
            ignored.meet(bob.clone(), start + seconds(second));
            assert_eq!(after(&mut ignored, start + seconds(second)), Phase::Ringing);
        }
        assert_eq!(after(&mut ignored, start + RINGS_FOR), UNANSWERED);
        assert_eq!(ignored.state(start).talked, Duration::ZERO);
    }

    #[test]
    fn the_end_depends_on_who_wants_it() {
        let now = Instant::now();
        let mut gathering = Gathering::new(Entrance::Ring, now);
        gathering.meet(someone(), now);
        gathering.hang_up();
        assert_eq!(gathering.phase, Phase::Ended(Ending::Declined));
        // It stays so.
        gathering.answer(now);
        gathering.meet(someone(), now);
        assert_eq!(gathering.phase, Phase::Ended(Ending::Declined));
        let mut gathering = Gathering::new(Entrance::Join, now);
        gathering.hang_up();
        assert_eq!(gathering.phase, UNANSWERED);
        let mut gathering = talking(now);
        gathering.hang_up();
        assert_eq!(gathering.phase, Phase::Ended(Ending::HungUp));
    }

    #[test]
    fn people_come_and_go() {
        let start = Instant::now();
        let mut gathering = talking(start);
        let (alice, bob) = (someone(), someone());
        assert!(gathering.meet(alice.clone(), start));
        assert!(gathering.meet(bob.clone(), start));
        let tags = |gathering: &Gathering| {
            let people = gathering.state(start).people.into_iter();
            people.map(|person| person.tag).collect::<Vec<_>>()
        };
        let mut both = [alice.tag, bob.tag];
        both.sort();
        assert_eq!(tags(&gathering), both, "always in the same order");
        let muted = Presence {
            muted: true,
            ..alice.clone()
        };
        assert!(!gathering.meet(muted.clone(), start + seconds(5)));
        let state = gathering.state(start);
        let silent = state.people.iter().filter(|person| person.muted);
        assert_eq!(silent.map(|it| it.tag).collect::<Vec<_>>(), [muted.tag]);
        // With another tag it is the same person.
        let back = Presence {
            who: alice.who,
            ..someone()
        };
        assert!(gathering.meet(back.clone(), start + seconds(5)));
        assert_eq!(gathering.people.len(), 2);

        assert_eq!(after(&mut gathering, start + GONE_AFTER), Phase::Talking);
        assert_eq!(tags(&gathering), [back.tag], "Bob has gone in silence");
        let alone = start + seconds(5) + GONE_AFTER;
        assert_eq!(after(&mut gathering, alone), Phase::Talking);
        assert!(tags(&gathering).is_empty());
        let last = alone + ALONE_FOR;
        assert_eq!(after(&mut gathering, last - INSTANT), Phase::Talking);
        assert_eq!(after(&mut gathering, last), Phase::Ended(Ending::HungUp));
    }

    #[test]
    fn one_can_be_without_the_relay_for_a_while() {
        let start = Instant::now();
        let mut gathering = talking(start);
        assert!(!gathering.state(start).weak);
        gathering.cut = Some(start);
        assert!(gathering.state(start).weak);
        let last = start + LOST_AFTER;
        assert_eq!(after(&mut gathering, last - INSTANT), Phase::Talking);
        assert_eq!(after(&mut gathering, last), Phase::Ended(Ending::Lost));

        let mut gathering = talking(start);
        assert!(!gathering.is_suspicious(start + SUSPICIOUS), "it is alone");
        gathering.meet(someone(), start);
        assert!(!gathering.is_suspicious(start + SUSPICIOUS - INSTANT));
        assert!(gathering.is_suspicious(start + SUSPICIOUS));
    }

    /// One that never reaches a relay: what happens is told by the test. With another key.
    fn running(entrance: Entrance) -> (Running, GroupKey) {
        let mut client = Client::open(Store::in_memory().unwrap()).unwrap();
        let relay = RelayAddress::new([1; 32], "relay.example").unwrap();
        client.create_group(&relay, "x", "x").unwrap();
        let group = client.chats().unwrap()[0].conversation.clone().unwrap();
        let room = RoomId::new().unwrap();
        let (relay, cipher) = client.enter_group_call(&group, room).unwrap();
        let key = client.group_call_key(&group, room).unwrap();
        let (commands, _) = mpsc::channel();
        let running = Running::new(
            relay,
            room,
            cipher,
            entrance,
            Box::new(|_, _| {}),
            GroupCall::new(commands),
        )
        .unwrap();
        (running, key)
    }

    fn unreachable() -> Happened {
        Happened::Joined(Err(Error::TooOld))
    }

    #[test]
    fn only_who_wants_the_call_is_told_that_it_failed() {
        let now = Instant::now();
        let (mut ringing, _) = running(Entrance::Ring);
        ringing.obey(Command::Line(0, unreachable()), now);
        assert_eq!(ringing.gathering.phase, Phase::Reaching);
        assert_eq!(ringing.retry, Some(now + RETRY));
        let (mut joining, _) = running(Entrance::Join);
        joining.obey(Command::Line(7, unreachable()), now);
        assert_eq!(joining.gathering.phase, Phase::Reaching, "an old line");
        joining.obey(Command::Line(0, unreachable()), now);
        assert_eq!(joining.gathering.phase, Phase::Ended(Ending::Failed));
    }

    /// A camera that nobody can reach, of someone whose tag is so much.
    fn camera(tag: u64) -> Presence {
        Presence {
            tag: Tag::from_number(tag),
            camera: Some(RoomId::new().unwrap()),
            ..someone()
        }
    }

    #[test]
    fn there_is_a_limit_to_the_cameras() {
        let (mut running, _) = running(Entrance::Start);
        let now = Instant::now();
        running.gathering.enter(now);
        for tag in 1..camera::MOST as u64 {
            running.gathering.meet(camera(tag), now);
        }
        assert_eq!(running.no_camera(), None);
        running.obey(Command::Film(true), now);
        running.settle_cameras(now);
        // If two were the last, everyone agrees on who stays.
        let last = camera(u64::MAX);
        running.gathering.meet(last.clone(), now);
        running.settle_cameras(now);
        assert!(running.filming.is_some());
        running.gathering.lose(last.tag, now);
        running.gathering.meet(camera(0), now);
        running.settle_cameras(now);
        assert!(running.filming.is_none());
        assert_eq!(running.no_camera(), Some(NoCamera::TooMany));
        running.gathering.lose(Tag::from_number(1), now);
        running.settle_cameras(now);
        assert!(running.filming.is_some(), "it still wants to");
        running.obey(Command::Film(false), now);
        running.settle_cameras(now);
        assert!(running.filming.is_none());
    }

    #[test]
    fn only_the_cameras_on_the_screen_are_watched() {
        let (mut running, _) = running(Entrance::Ring);
        let now = Instant::now();
        let mut someone = camera(1);
        let tag = someone.tag;
        running.gathering.meet(someone.clone(), now);
        running.obey(Command::Look(tag, true), now);
        running.settle_cameras(now);
        assert!(running.watching.is_empty(), "not before it is answered");
        running.gathering.answer(now);
        running.settle_cameras(now);
        let first = running.watching[0].seat();
        running.settle_cameras(now);
        assert_eq!(running.watching[0].seat(), first);
        // Off, and on again.
        someone = Presence { tag, ..camera(1) };
        running.gathering.meet(someone, now);
        running.settle_cameras(now);
        assert_eq!(running.watching.len(), 1);
        assert_ne!(running.watching[0].seat(), first);
        running.obey(Command::Look(tag, false), now);
        running.settle_cameras(now);
        assert!(running.watching.is_empty());
    }

    #[test]
    fn a_camera_given_up_is_paused() {
        let (mut running, _) = running(Entrance::Start);
        let now = Instant::now();
        running.gathering.enter(now);
        for tag in [1, 2, 3] {
            running.gathering.meet(camera(tag), now);
        }
        for tag in [2, 1] {
            running.obey(Command::Look(Tag::from_number(tag), true), now);
        }
        running.attention.pass_time(true, 2, now + seconds(5));
        running.settle_cameras(now);
        running.tell();
        let people = running.told.unwrap().people;
        let paused = people.iter().map(|person| person.paused);
        assert_eq!(paused.collect::<Vec<_>>(), [true, false, false]);
        assert_eq!(running.watching[0].owner, Tag::from_number(2));
    }

    #[test]
    fn the_old_key_is_forgotten_after_a_while() {
        let (mut running, key) = running(Entrance::Start);
        let now = Instant::now();
        assert!(
            running.obey(Command::Renew(key), now),
            "the others are told"
        );
        running.look_around(now + SEEN_BY_ALL - INSTANT);
        assert!(running.renewed.is_some());
        running.look_around(now + SEEN_BY_ALL);
        assert!(running.renewed.is_none());
    }
}
