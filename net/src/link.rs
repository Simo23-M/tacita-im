//! The threads of one's place in a room of the relay: one reads, one writes. They only
//! carry packets, so they are the same for all the kinds of calls, and for browsers.

use std::collections::VecDeque;
use std::io;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Instant;

use crate::line::{self, Cutter, Joined};
use crate::relay::Error;

/// Packets of voice that can wait to leave: a fifth of a second of voice. What comes later is lost,
/// which is better than hearing everything late.
const WAITING: usize = 10;
/// The same for pictures: two of the largest. [`Pace`](crate::video::Pace) stops much
/// earlier.
const WAITING_PICTURES: usize = 256;

/// What a line tells whoever has asked for it, in this order.
pub enum Happened {
    /// `None` if nobody is in the room. Nothing follows, as after an error.
    Joined(Result<Option<Line>, Error>),
    Packet(Vec<u8>),
    Ended,
}

/// Joins a room without waiting for it, and tells how it goes. `seal` encrypts what leaves,
/// and `tell` returns whether anyone still listens.
pub fn join(
    join: impl FnOnce() -> Result<Option<Joined>, Error> + Send + 'static,
    seal: impl Fn(&[u8]) -> Option<Vec<u8>> + Send + 'static,
    tell: impl Fn(Happened) -> bool + Send + 'static,
) {
    thread::spawn(move || {
        let Joined {
            reader,
            writer,
            rate,
        } = match join() {
            Ok(Some(joined)) => joined,
            Ok(None) => {
                tell(Happened::Joined(Ok(None)));
                return;
            }
            Err(error) => {
                tell(Happened::Joined(Err(error)));
                return;
            }
        };
        let line = Line {
            cutter: writer.cutter(),
            leaving: start_writing(writer, seal),
            since: Instant::now(),
            rate,
        };
        tell(Happened::Joined(Ok(Some(line))));
        let _ = read(reader, &tell);
        tell(Happened::Ended);
    });
}

/// A connection to the room.
pub struct Line {
    pub leaving: Arc<Leaving>,
    pub cutter: Cutter,
    pub since: Instant,
    /// What the relay lets this side send: see [`Pace::allow`](crate::video::Pace::allow).
    pub rate: Option<u32>,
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
pub struct Leaving {
    pub(crate) packets: Mutex<Packets>,
    changed: Condvar,
}

#[derive(Default)]
pub(crate) struct Packets {
    pub voice: VecDeque<Vec<u8>>,
    pub pictures: VecDeque<Vec<u8>>,
    /// The line ends after the last word. Pictures are not waited for.
    ended: bool,
}

impl Leaving {
    /// Lost if too many are waiting.
    pub fn say(&self, packet: Vec<u8>) {
        let mut packets = lock(&self.packets);
        if packets.voice.len() < WAITING {
            packets.voice.push_back(packet);
            self.changed.notify_one();
        }
    }

    /// Never lost while the line lasts, as the last word must be.
    pub fn insist(&self, packet: Vec<u8>) {
        lock(&self.packets).voice.push_back(packet);
        self.changed.notify_one();
    }

    /// All the pieces or none.
    pub fn show(&self, pieces: Vec<Vec<u8>>) {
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

pub fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Passes packets on until the line ends, or nobody wants them any more.
fn read(mut reader: line::Reader, tell: &impl Fn(Happened) -> bool) -> io::Result<()> {
    while tell(Happened::Packet(reader.receive()?)) {}
    Ok(())
}

/// Writes what is put in the result until the [`Line`] is dropped.
pub fn start_writing(
    writer: line::Writer,
    seal: impl Fn(&[u8]) -> Option<Vec<u8>> + Send + 'static,
) -> Arc<Leaving> {
    let leaving = Arc::new(Leaving::default());
    let packets = leaving.clone();
    thread::spawn(move || {
        while let Some(packet) = packets.next() {
            // Encrypting never fails with a good key, and the call would end by itself.
            if seal(&packet).is_some_and(|packet| writer.write(&packet).is_err()) {
                writer.cutter().cut();
                return;
            }
        }
    });
    leaving
}

#[cfg(test)]
mod tests {
    use super::*;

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
        leaving.insist(vec![7]);
        lock(&leaving.packets).ended = true;
        for _ in 0..WAITING {
            assert_eq!(leaving.next(), Some(vec![6]));
        }
        assert_eq!(leaving.next(), Some(vec![7]));
        assert_eq!(leaving.next(), None, "pictures are not waited for");
        assert_eq!(lock(&leaving.packets).pictures.len(), WAITING_PICTURES);
    }
}
