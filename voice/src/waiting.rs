//! Packets that have arrived and wait for their turn.
//!
//! They leave every 20 ms and arrive when the network wants. Keeping a few aside hides the
//! difference, but each one adds 20 ms between speaking and being heard. How many are
//! needed is learned from what happens.

use std::collections::VecDeque;

use crate::{FRAME, RATE};

/// Packets in a second.
const SECOND: u32 = (RATE / FRAME) as u32;
/// The fewest kept aside, and the most: 40 ms and 400 ms.
const FEWEST: usize = 2;
const MOST: usize = 20;
/// With so many more than needed a delay has just ended: catch up at once.
const FAR_BEHIND: usize = 10;
/// How long nothing must run out before trying with one less.
const CALM: u32 = 15 * SECOND;
/// How long to look before deciding that there are always too many.
const LOOK: u32 = 2 * SECOND;
/// How many missing packets in a row the decoder can hide.
const HIDDEN: u64 = 5;

/// What to play now.
#[derive(Debug, PartialEq, Eq)]
pub enum Next {
    Packet(Vec<u8>),
    /// It was lost, or is late.
    Missing,
    /// Nobody has spoken yet, or for a while.
    Silence,
}

pub struct Waiting {
    /// With growing numbers.
    packets: VecDeque<(u64, Vec<u8>)>,
    /// How many to have before starting.
    target: usize,
    playing: bool,
    /// The number after the last played.
    expected: u64,
    /// How many times in a row there was nothing to play.
    missing: u64,
    /// For how many packets nothing has run out.
    calm: u32,
    /// The fewest seen aside since looking, and for how many packets.
    fewest: usize,
    looked: u32,
}

impl Default for Waiting {
    fn default() -> Self {
        Self {
            packets: VecDeque::new(),
            target: FEWEST,
            playing: false,
            expected: 0,
            // Silence until the first packet.
            missing: HIDDEN,
            calm: 0,
            fewest: usize::MAX,
            looked: 0,
        }
    }
}

impl Waiting {
    pub fn arrived(&mut self, number: u64, packet: Vec<u8>) {
        if self.packets.back().is_some_and(|last| last.0 >= number) {
            return;
        }
        self.packets.push_back((number, packet));
        if self.packets.len() > self.target + FAR_BEHIND {
            // What was said during the delay is lost, or everything after it would be late.
            let extra = self.packets.len() - self.target;
            self.packets.drain(..extra);
            self.expected = self.packets[0].0;
        }
    }

    pub fn next(&mut self) -> Next {
        if !self.playing {
            if self.packets.len() < self.target {
                return self.nothing();
            }
            self.playing = true;
            self.expected = self.packets[0].0;
        }
        self.settle();
        let Some(&(number, _)) = self.packets.front() else {
            // Too few were aside.
            self.playing = false;
            self.target = (self.target + 1).min(MOST);
            self.calm = 0;
            return self.nothing();
        };
        let lost = number.saturating_sub(self.expected);
        if (1..=HIDDEN).contains(&lost) {
            self.expected += 1;
            return Next::Missing;
        }
        self.expected = number + 1;
        self.missing = 0;
        match self.packets.pop_front() {
            Some((_, packet)) => Next::Packet(packet),
            None => Next::Missing,
        }
    }

    fn nothing(&mut self) -> Next {
        if self.missing >= HIDDEN {
            return Next::Silence;
        }
        self.missing += 1;
        Next::Missing
    }

    /// Learns how many packets are needed, and throws some away when there are always more.
    fn settle(&mut self) {
        self.calm += 1;
        if self.calm >= CALM {
            self.calm = 0;
            self.target = (self.target - 1).max(FEWEST);
        }
        self.fewest = self.fewest.min(self.packets.len());
        self.looked += 1;
        if self.looked >= LOOK {
            if self.fewest > self.target {
                // Not all: skipping a little is less audible.
                let extra = (self.fewest - self.target).div_ceil(2);
                self.packets.drain(..extra);
                if let Some(first) = self.packets.front() {
                    self.expected = first.0;
                }
            }
            self.fewest = usize::MAX;
            self.looked = 0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn packet(number: u64) -> Vec<u8> {
        number.to_be_bytes().to_vec()
    }

    /// Plays one packet for each that is sent, which arrives `delay` packets later.
    /// Returns what was played.
    fn run(waiting: &mut Waiting, from: u64, count: u64, delay: impl Fn(u64) -> u64) -> Vec<Next> {
        let mut sent: VecDeque<(u64, u64)> = VecDeque::new();
        (from..from + count)
            .map(|now| {
                // TCP: what is late also holds up what follows.
                let before = sent.back().map_or(0, |last| last.0);
                sent.push_back(((now + delay(now)).max(before), now));
                while sent.front().is_some_and(|first| first.0 <= now) {
                    let number = sent.pop_front().unwrap().1;
                    waiting.arrived(number, packet(number));
                }
                waiting.next()
            })
            .collect()
    }

    fn played(all: &[Next]) -> usize {
        all.iter().filter(|n| matches!(n, Next::Packet(_))).count()
    }

    #[test]
    fn a_good_network_adds_little_delay() {
        let mut waiting = Waiting::default();
        assert_eq!(waiting.next(), Next::Silence);
        let all = run(&mut waiting, 0, 500, |_| 0);
        assert_eq!(all[0], Next::Silence);
        let expected: Vec<_> = (0..499).map(|n| Next::Packet(packet(n))).collect();
        assert_eq!(all[1..], expected);
    }

    #[test]
    fn an_uneven_network_is_learned() {
        let mut waiting = Waiting::default();
        // Every second something is 100 ms late.
        let late = |n: u64| if n.is_multiple_of(50) { 5 } else { 0 };
        run(&mut waiting, 0, 500, late);
        let all = run(&mut waiting, 500, 500, late);
        assert_eq!(played(&all), 500);
        assert!(
            (5..=8).contains(&waiting.packets.len()),
            "{}",
            waiting.packets.len()
        );
        // When it gets better the delay goes away.
        let all = run(&mut waiting, 1000, 10_000, |_| 0);
        assert_eq!(waiting.target, FEWEST);
        assert!(waiting.packets.len() <= FEWEST + 1);
        assert!(played(&all) >= 9_980, "{}", played(&all));
    }

    #[test]
    fn after_a_long_break_nothing_is_late() {
        let mut waiting = Waiting::default();
        run(&mut waiting, 0, 100, |_| 0);
        // Nothing for two seconds, then everything together.
        let all = run(&mut waiting, 100, 200, |n| 200_u64.saturating_sub(n));
        assert!(matches!(all[2], Next::Missing));
        let hidden = all.iter().filter(|n| **n == Next::Missing).count();
        assert_eq!(hidden as u64, HIDDEN);
        assert_eq!(all[60], Next::Silence);
        let behind = |all: &[Next], now: u64| match all.last() {
            Some(Next::Packet(last)) => {
                now - u64::from_be_bytes(last.as_slice().try_into().unwrap())
            }
            _ => panic!("nothing is playing"),
        };
        assert!(behind(&all, 299) <= (FEWEST + FAR_BEHIND + 1) as u64);
        let all = run(&mut waiting, 300, 500, |_| 0);
        assert!(
            behind(&all, 799) <= FEWEST as u64 + 2,
            "{}",
            behind(&all, 799)
        );
    }

    #[test]
    fn lost_packets_keep_their_place() {
        let mut waiting = Waiting::default();
        for number in [0, 1, 4, 5, 90, 91, 92] {
            waiting.arrived(number, packet(number));
        }
        // Repeated or late: the cipher does not let them through, but they would do no harm.
        waiting.arrived(91, packet(0));
        let all: Vec<_> = (0..10).map(|_| waiting.next()).collect();
        let packets = [0, 1, 4, 5, 90, 91, 92].map(|n| Next::Packet(packet(n)));
        assert_eq!(all[..2], packets[..2]);
        assert_eq!(all[2..4], [Next::Missing, Next::Missing]);
        // Too many to hide: it goes on.
        assert_eq!(all[4..9], packets[2..]);
        assert_eq!(all[9], Next::Missing);
    }
}
