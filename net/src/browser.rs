//! Showing the chats of this device in a browser. See ADR 0033.
//!
//! It keeps the channel of [`tacita_browser`] open through the relay, and comes back when
//! the connection is lost. What the messages mean is up to whoever uses it.

use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread;
use std::time::{Duration, Instant};

use tacita_browser::{Code, Phone, Received};
use tacita_core::address::RelayAddress;
use tacita_core::call::RoomId;

use crate::line::{self, Place};
use crate::link::{self, Happened, Line};
use crate::relay::Error;

/// How often to look at the clock.
const TICK: Duration = Duration::from_millis(500);
/// How often to greet a page that has not answered.
const GREET: Duration = Duration::from_secs(2);
/// How often to say nothing: the relay sends away those who are silent.
const STAY: Duration = Duration::from_secs(10);
/// Between two attempts to join, at first. It doubles up to [`LONGEST_RETRY`].
const RETRY: Duration = Duration::from_secs(1);
const LONGEST_RETRY: Duration = Duration::from_secs(30);
/// How long to look for the page that has shown the code.
const LOOK_FOR: Duration = Duration::from_secs(30);
/// The page says that it is there more often than this, also when it is asleep.
const AWAY_AFTER: Duration = Duration::from_secs(150);
/// A page that was closed without saying so.
const GONE_AFTER: Duration = Duration::from_secs(60 * 60);
/// Somebody else's computer may be forgotten with the chats on it.
const LASTS: Duration = Duration::from_secs(12 * 60 * 60);

#[derive(Debug)]
pub enum Event {
    /// The page is there, also again. What it has not received must be told again.
    Linked,
    Message(Vec<u8>),
    /// The page, or this device, has lost its connection. It may come back.
    Away,
    /// Nothing follows.
    Over(Ending),
}

#[derive(Debug)]
pub enum Ending {
    /// This device has closed it.
    Closed,
    /// The page has not been there for too long, or never was.
    Gone,
    /// It has lasted enough.
    TooLong,
    /// The relay cannot be used.
    Failed(Error),
}

enum Command {
    Send(Vec<u8>),
    Close,
    /// From the line with this number.
    Line(u32, Happened),
}

/// The link with a page. It ends when dropped.
pub struct BrowserLink(Sender<Command>);

impl BrowserLink {
    /// Joins the page that has shown this code. The relay must be the one that the code
    /// names. `on_event` is called from the thread of the link: what takes time holds it up.
    pub fn start(
        relay: RelayAddress,
        code: &Code,
        on_event: impl FnMut(Event) + Send + 'static,
    ) -> Result<Self, tacita_browser::Error> {
        let (commands, arriving) = mpsc::channel();
        let running = Running {
            relay,
            room: RoomId::from_bytes(code.room()),
            phone: Phone::new(code)?,
            on_event: Box::new(on_event),
            commands: commands.clone(),
            attempt: 0,
            line: None,
            joined: false,
            retry: None,
            pause: RETRY,
            times: Times::new(Instant::now()),
        };
        thread::spawn(move || running.run(&arriving));
        Ok(Self(commands))
    }

    /// Lost if the page is not there: see [`Event::Linked`].
    pub fn send(&self, message: Vec<u8>) {
        let _ = self.0.send(Command::Send(message));
    }

    pub fn close(&self) {
        let _ = self.0.send(Command::Close);
    }
}

impl Drop for BrowserLink {
    fn drop(&mut self) {
        self.close();
    }
}

/// When things happened, and what follows.
struct Times {
    started: Instant,
    /// The page has proved to be there.
    heard: Option<Instant>,
    away: bool,
}

impl Times {
    fn new(now: Instant) -> Self {
        Self {
            started: now,
            heard: None,
            away: false,
        }
    }

    fn hear(&mut self, now: Instant) {
        self.heard = Some(now);
        self.away = false;
    }

    /// Whether the page has just gone away.
    fn goes_away(&mut self, now: Instant) -> bool {
        let silent = (self.heard).is_some_and(|heard| now - heard >= AWAY_AFTER);
        silent && !std::mem::replace(&mut self.away, true)
    }

    fn ending(&self, now: Instant) -> Option<Ending> {
        if now - self.started >= LASTS {
            return Some(Ending::TooLong);
        }
        let gone = match self.heard {
            Some(heard) => now - heard >= GONE_AFTER,
            None => now - self.started >= LOOK_FOR,
        };
        gone.then_some(Ending::Gone)
    }
}

struct Running {
    relay: RelayAddress,
    room: RoomId,
    phone: Phone,
    on_event: Box<dyn FnMut(Event) + Send>,
    commands: Sender<Command>,
    /// Grows with each line. What comes from the old ones does not count.
    attempt: u32,
    line: Option<Line>,
    joined: bool,
    /// When to join again.
    retry: Option<Instant>,
    pause: Duration,
    times: Times,
}

impl Running {
    fn run(mut self, arriving: &Receiver<Command>) {
        self.join();
        let (mut greeted, mut stayed) = (Instant::now(), Instant::now());
        let ending = loop {
            let ending = match arriving.recv_timeout(TICK) {
                Ok(Command::Close) | Err(RecvTimeoutError::Disconnected) => Some(Ending::Closed),
                Ok(Command::Send(message)) => {
                    self.send(&message);
                    None
                }
                Ok(Command::Line(attempt, happened)) => self.line_says(attempt, happened),
                Err(RecvTimeoutError::Timeout) => None,
            };
            let now = Instant::now();
            if let Some(ending) = ending.or_else(|| self.times.ending(now)) {
                break ending;
            }
            if self.times.goes_away(now) {
                (self.on_event)(Event::Away);
            }
            if self.retry.is_some_and(|when| now >= when) {
                self.join();
            }
            if !self.phone.linked() && now - greeted >= GREET {
                greeted = now;
                self.say(self.phone.hello());
            }
            if now - stayed >= STAY {
                stayed = now;
                self.say(Vec::new());
            }
        };
        // The page learns it from what was sent before this, or by itself after a while.
        self.line = None;
        (self.on_event)(Event::Over(ending));
    }

    fn line_says(&mut self, attempt: u32, happened: Happened) -> Option<Ending> {
        if attempt != self.attempt {
            // From a line that does not count any more.
            if let Happened::Joined(Ok(Some(line))) = happened {
                line.cutter.cut();
            }
            return None;
        }
        match happened {
            Happened::Joined(Ok(Some(line))) => {
                self.line = Some(line);
                self.joined = true;
                self.pause = RETRY;
                self.greet_anew();
            }
            Happened::Joined(Err(error)) if !self.joined => return Some(Ending::Failed(error)),
            Happened::Joined(_) | Happened::Ended => self.join_later(),
            Happened::Packet(packet) => self.hear(&packet),
        }
        None
    }

    fn hear(&mut self, packet: &[u8]) {
        let was_linked = self.phone.linked();
        match self.phone.receive(packet) {
            Ok(Received::Reply(answer)) => {
                self.say(answer);
                if was_linked && !self.phone.linked() {
                    self.go_away();
                }
            }
            Ok(Received::Linked) => {
                self.times.hear(Instant::now());
                (self.on_event)(Event::Linked);
            }
            Ok(Received::Message(message)) => {
                self.times.hear(Instant::now());
                (self.on_event)(Event::Message(message));
            }
            // Empty messages, which say only that the page is there. Those that did not
            // really come from it are errors, or arrive without being linked.
            Ok(Received::Nothing) => {
                if self.phone.linked() && !packet.is_empty() {
                    self.times.hear(Instant::now());
                }
            }
            // Something was lost. New keys, and a new start.
            Err(_) => {
                self.greet_anew();
                self.go_away();
            }
        }
    }

    fn greet_anew(&mut self) {
        // Without randomness it is as if the page were not there.
        if let Ok(hello) = self.phone.enter() {
            self.say(hello);
        }
    }

    fn send(&mut self, message: &[u8]) {
        for packet in self.phone.seal(message).unwrap_or_default() {
            self.say(packet);
        }
    }

    fn say(&self, packet: Vec<u8>) {
        if let Some(line) = &self.line {
            line.leaving.insist(packet);
        }
    }

    fn go_away(&mut self) {
        if self.times.heard.is_some() && !std::mem::replace(&mut self.times.away, true) {
            (self.on_event)(Event::Away);
        }
    }

    fn join_later(&mut self) {
        self.line = None;
        self.retry = Some(Instant::now() + self.pause);
        self.pause = (2 * self.pause).min(LONGEST_RETRY);
        self.go_away();
    }

    fn join(&mut self) {
        self.retry = None;
        self.attempt += 1;
        let (attempt, commands) = (self.attempt, self.commands.clone());
        let (relay, room) = (self.relay.clone(), self.room);
        link::join(
            move || line::join(&relay, room, Place::Browser),
            |packet| Some(packet.to_vec()),
            move |happened| commands.send(Command::Line(attempt, happened)).is_ok(),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_link_does_not_last_for_ever() {
        let start = Instant::now();
        let instant = Duration::from_millis(1);
        let mut times = Times::new(start);
        assert!(times.ending(start + LOOK_FOR - instant).is_none());
        let never = times.ending(start + LOOK_FOR);
        assert!(matches!(never, Some(Ending::Gone)));
        assert!(!times.goes_away(start + LOOK_FOR), "it never came");

        times.hear(start);
        assert!(!times.goes_away(start + AWAY_AFTER - instant));
        assert!(times.goes_away(start + AWAY_AFTER));
        assert!(!times.goes_away(start + AWAY_AFTER), "once");
        assert!(times.ending(start + GONE_AFTER - instant).is_none());
        assert!(matches!(
            times.ending(start + GONE_AFTER),
            Some(Ending::Gone)
        ));

        times.hear(start + LASTS - instant);
        assert!(!times.away);
        assert!(times.ending(start + LASTS - instant).is_none());
        assert!(matches!(times.ending(start + LASTS), Some(Ending::TooLong)));
    }
}
