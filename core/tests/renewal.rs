//! Keys that are replaced while people write. See ADR 0018.

mod common;

use std::collections::VecDeque;
use std::path::Path;

use common::TestDevice;
use tacita_core::Error;
use tacita_core::device::ConversationId;

fn connect(alice: &mut TestDevice, bob: &mut TestDevice) -> ConversationId {
    let key_package = bob.key_package().unwrap();
    let (id, welcome) = alice
        .start_conversation(&bob.identity(), &key_package)
        .unwrap();
    bob.join(&welcome).unwrap();
    id
}

fn connected() -> (TestDevice, TestDevice, ConversationId) {
    let (mut alice, mut bob) = (TestDevice::new().unwrap(), TestDevice::new().unwrap());
    let id = connect(&mut alice, &mut bob);
    (alice, bob, id)
}

/// `from` writes and `to` reads. Returns what travelled.
fn say(from: &mut TestDevice, to: &mut TestDevice, id: &ConversationId) -> Vec<u8> {
    let wire = from.encrypt(id, b"hello").unwrap();
    assert_eq!(to.decrypt(id, &wire).unwrap(), b"hello");
    wire
}

/// Works like a stolen copy of the device: it has all of its keys.
fn steal(database: &Path) -> TestDevice {
    let copy = database.with_extension("stolen");
    std::fs::copy(database, &copy).unwrap();
    TestDevice::open(&copy).unwrap()
}

#[test]
fn stolen_keys_stop_working_when_their_owner_writes() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("bob.db");
    let (mut alice, mut bob) = (TestDevice::new().unwrap(), TestDevice::open(&path).unwrap());
    let id = connect(&mut alice, &mut bob);
    say(&mut alice, &mut bob, &id);
    say(&mut bob, &mut alice, &id);

    let mut thief = steal(&path);
    // Alice's renewal is of no use: it is Bob's keys that were stolen.
    for _ in 0..3 {
        let wire = say(&mut alice, &mut bob, &id);
        assert_eq!(thief.decrypt(&id, &wire).unwrap(), b"hello");
    }
    say(&mut bob, &mut alice, &id);
    for _ in 0..3 {
        let wire = say(&mut alice, &mut bob, &id);
        assert_eq!(thief.decrypt(&id, &wire), Err(Error::Rejected));
        say(&mut bob, &mut alice, &id);
    }
}

#[test]
fn messages_that_cross_are_read() {
    let (mut alice, mut bob, id) = connected();
    say(&mut bob, &mut alice, &id);
    for _ in 0..3 {
        let from_alice = [(); 3].map(|()| alice.encrypt(&id, b"one").unwrap());
        let from_bob = [(); 3].map(|()| bob.encrypt(&id, b"two").unwrap());
        for wire in &from_bob {
            assert_eq!(alice.decrypt(&id, wire).unwrap(), b"two");
        }
        for wire in &from_alice {
            assert_eq!(bob.decrypt(&id, wire).unwrap(), b"one");
        }
    }
}

#[test]
fn a_renewal_is_sent_until_it_has_arrived() {
    let (mut alice, mut bob, id) = connected();
    let plain = alice.encrypt(&id, b"hello").unwrap().len();
    // Bob renews, and his first messages are lost.
    for _ in 0..5 {
        assert!(bob.encrypt(&id, b"hello").unwrap().len() > plain);
    }
    say(&mut bob, &mut alice, &id);
    // Written before Alice's answer, so he cannot know yet.
    assert!(say(&mut bob, &mut alice, &id).len() > plain);
    say(&mut alice, &mut bob, &id);

    // The same for Alice, whose renewal has just arrived.
    assert!(say(&mut alice, &mut bob, &id).len() > plain);
    say(&mut bob, &mut alice, &id);
    let answer = alice.encrypt(&id, b"hello").unwrap();
    assert_eq!(bob.decrypt(&id, &answer).unwrap(), b"hello");
}

#[test]
fn an_answer_with_the_same_keys_confirms_the_renewal() {
    let (mut alice, mut bob, id) = connected();
    let plain = alice.encrypt(&id, b"hello").unwrap().len();
    say(&mut bob, &mut alice, &id); // Bob renews.
    say(&mut alice, &mut bob, &id); // Alice renews: Bob's has arrived.
    let crossed = bob.encrypt(&id, b"hello").unwrap(); // Bob again.
    alice.decrypt(&id, &crossed).unwrap();
    // Alice has nothing left to repeat, except a new renewal of her own.
    let renewing = alice.encrypt(&id, b"hello").unwrap().len();
    assert!(renewing > plain);
    assert_eq!(alice.encrypt(&id, b"hello").unwrap().len(), renewing);
}

#[test]
fn a_message_that_fails_does_not_apply_its_renewal() {
    let (mut alice, mut bob, id) = connected();
    let good = bob.encrypt(&id, b"hello").unwrap();
    let mut bad = good.clone();
    *bad.last_mut().unwrap() ^= 1;
    assert_eq!(alice.decrypt(&id, &bad), Err(Error::Rejected));
    // She still reads and writes with the first keys.
    say(&mut alice, &mut bob, &id);
    assert_eq!(alice.decrypt(&id, &good).unwrap(), b"hello");
}

/// Small and repeatable. Not for anything secret.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % sides
    }
}

#[test]
fn any_mix_of_writing_reading_and_losing_works() {
    for seed in 1..=20 {
        let mut dice = Dice(seed);
        let (alice, bob, id) = connected();
        let mut devices = [alice, bob];
        // What is on its way to each of them.
        let mut queues = [VecDeque::new(), VecDeque::new()];
        for step in 0_u32..150 {
            let who = usize::from(dice.roll(2) == 0);
            match dice.roll(5) {
                0 | 1 => {
                    let text = step.to_be_bytes();
                    let wire = devices[who].encrypt(&id, &text).unwrap();
                    queues[1 - who].push_back((text, wire));
                }
                2 | 3 => {
                    if let Some((text, wire)) = queues[who].pop_front() {
                        let read = devices[who].decrypt(&id, &wire);
                        assert_eq!(read.as_deref(), Ok(&text[..]), "seed {seed} step {step}");
                    }
                }
                _ => drop(queues[who].pop_front()),
            }
        }
    }
}
