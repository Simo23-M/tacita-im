//! Photos and other files, with a relay made of a map.

mod common;
#[path = "common/pair.rs"]
mod pair;

use std::collections::HashMap;

use common::relay;
use pair::{chat, client, connect, deliver};
use tacita_core::client::files::{Direction, FileState, Manner, Outcome, Transfer, Work};
use tacita_core::client::stickers::MAX_STICKER;
use tacita_core::client::{Client, Event, Message};
use tacita_core::content::Content;
use tacita_core::device::ConversationId;
use tacita_core::media::{About, Format, Kind, MAX_FILE, PART, PartId, Viewing};
use tacita_core::{Error, Result};

fn about(caption: &str) -> About {
    About {
        kind: Kind::Photo,
        format: Format::Jpeg,
        width: 640,
        height: 480,
        duration: 0,
        preview: vec![1, 2, 3],
        caption: caption.into(),
        name: String::new(),
    }
}

/// Bytes that differ everywhere, so that parts in the wrong place are noticed.
fn bytes(len: usize) -> Vec<u8> {
    let numbers = (0..).map(|n: u32| n.wrapping_mul(2_654_435_761).to_be_bytes()[0]);
    numbers.take(len).collect()
}

/// The parts on the relay, with the keys that allow erasing them.
#[derive(Default)]
struct Relay(HashMap<PartId, (Vec<u8>, [u8; 16])>);

impl Relay {
    fn answer(&mut self, transfer: &Transfer) -> Outcome {
        match &transfer.work {
            Work::Send(part, erase) => {
                let part = (part.clone(), erase.to_bytes());
                self.0.entry(transfer.part).or_insert(part);
                Outcome::Done
            }
            Work::Fetch => match self.0.get(&transfer.part) {
                Some((part, _)) => Outcome::Fetched(part.clone()),
                None => Outcome::Missing,
            },
            Work::Erase(key) => {
                let held = self.0.remove(&transfer.part);
                assert!(held.is_none_or(|(_, erase)| erase == key.to_bytes()));
                Outcome::Done
            }
        }
    }

    /// Does up to `limit` things, and returns how many.
    fn work(&mut self, client: &mut Client, direction: Direction, limit: usize) -> usize {
        for done in 0..limit {
            let Some(transfer) = client.next_transfer(direction, &[]).unwrap() else {
                return done;
            };
            let outcome = self.answer(&transfer);
            client.transferred(&transfer, outcome).unwrap();
        }
        limit
    }

    fn up(&mut self, client: &mut Client) {
        self.work(client, Direction::Up, usize::MAX);
    }

    fn down(&mut self, client: &mut Client) {
        self.work(client, Direction::Down, usize::MAX);
    }
}

fn last(client: &mut Client, conversation: &ConversationId) -> Message {
    client.history(conversation, 1).unwrap().pop().unwrap()
}

fn read(client: &mut Client, conversation: &ConversationId) -> Result<Vec<u8>> {
    let message = last(client, conversation).number;
    client.file(message)
}

#[test]
fn a_photo_arrives_and_leaves_nothing_on_the_relay() {
    let (mut ann, mut bob, mut relay) = (client(), client(), Relay::default());
    let conversation = connect(&mut ann, &mut bob);
    let photo = bytes(2 * PART + 5);
    ann.send_file(&conversation, about("Guarda"), &photo, Manner::default())
        .unwrap();
    // The sender sees it at once, and nobody is told before it can be fetched.
    let sending = last(&mut ann, &conversation);
    assert!(sending.waiting && sending.file == Some(FileState::Sending(0, 3)));
    assert_eq!(read(&mut ann, &conversation), Ok(photo.clone()));
    assert_eq!(relay.work(&mut ann, Direction::Up, 2), 2);
    assert_eq!(ann.unsent(), Ok(0));
    assert_eq!(
        last(&mut ann, &conversation).file,
        Some(FileState::Sending(2, 3))
    );
    relay.up(&mut ann);
    assert_eq!(ann.unsent(), Ok(1));
    assert!(last(&mut ann, &conversation).waiting);

    let events = deliver(&mut ann, &mut bob);
    assert!(
        matches!(&events[..], [Event::Message(_, Content::Media(media))]
        if media.about == about("Guarda") && media.size() == photo.len() as u64)
    );
    let sent = last(&mut ann, &conversation);
    assert!(!sent.waiting && sent.file == Some(FileState::Here));

    let arriving = last(&mut bob, &conversation);
    assert_eq!(arriving.file, Some(FileState::Fetching(0, 3)));
    assert_eq!(read(&mut bob, &conversation), Err(Error::NoFile));
    assert_eq!(chat(&mut bob, &conversation).unread, 1);
    relay.work(&mut bob, Direction::Down, 3);
    assert_eq!(read(&mut bob, &conversation), Ok(photo.clone()));
    assert_eq!(relay.0.len(), 3);
    relay.down(&mut bob);
    assert!(relay.0.is_empty());
    assert_eq!(read(&mut bob, &conversation), Ok(photo));
    assert_eq!(relay.work(&mut ann, Direction::Down, 9), 0);
}

#[test]
fn a_stop_at_any_moment_loses_nothing() {
    let folder = tempfile::tempdir().unwrap();
    let open = |name: &str| {
        let secret = tacita_core::store::Secret::Key([7; 32]);
        let store = tacita_core::store::Store::open(&folder.path().join(name), &secret);
        Client::trusting(store.unwrap(), pair::verify).unwrap()
    };
    let mut relay = Relay::default();
    let (mut ann, mut bob) = (open("ann"), open("bob"));
    let conversation = connect(&mut ann, &mut bob);
    let photo = bytes(2 * PART + 5);
    ann.send_file(&conversation, about(""), &photo, Manner::default())
        .unwrap();
    loop {
        // The relay does it, but the answer is lost.
        if let Some(transfer) = ann.next_transfer(Direction::Up, &[]).unwrap() {
            relay.answer(&transfer);
        }
        drop(ann);
        ann = open("ann");
        if relay.work(&mut ann, Direction::Up, 1) == 0 {
            break;
        }
    }
    deliver(&mut ann, &mut bob);
    loop {
        if let Some(transfer) = bob.next_transfer(Direction::Down, &[]).unwrap() {
            relay.answer(&transfer);
        }
        drop(bob);
        bob = open("bob");
        if relay.work(&mut bob, Direction::Down, 1) == 0 {
            break;
        }
        if relay.0.len() == 3 {
            // Not told that anything is missing while it is only slow.
            assert_ne!(last(&mut bob, &conversation).file, Some(FileState::Gone));
        }
    }
    assert_eq!(read(&mut bob, &conversation), Ok(photo));
    assert!(relay.0.is_empty());
}

#[test]
fn a_repeated_answer_does_not_count_twice() {
    let (mut ann, mut bob, mut relay) = (client(), client(), Relay::default());
    let conversation = connect(&mut ann, &mut bob);
    let photo = bytes(2 * PART);
    ann.send_file(&conversation, about(""), &photo, Manner::default())
        .unwrap();
    let first = ann.next_transfer(Direction::Up, &[]).unwrap().unwrap();
    relay.answer(&first);
    for _ in 0..3 {
        ann.transferred(&first, Outcome::Done).unwrap();
    }
    assert_eq!(
        last(&mut ann, &conversation).file,
        Some(FileState::Sending(1, 2))
    );
    relay.up(&mut ann);
    deliver(&mut ann, &mut bob);
    relay.down(&mut bob);
    assert_eq!(read(&mut bob, &conversation), Ok(photo));
}

#[test]
fn large_files_wait_for_someone_to_ask() {
    let (mut ann, mut bob, mut relay) = (client(), client(), Relay::default());
    let conversation = connect(&mut ann, &mut bob);
    let video = About {
        kind: Kind::Video,
        format: Format::Mp4,
        ..about("")
    };
    let data = bytes(8 * 1024 * 1024 + 1);
    ann.send_file(&conversation, video.clone(), &data, Manner::default())
        .unwrap();
    relay.up(&mut ann);
    deliver(&mut ann, &mut bob);
    let message = last(&mut bob, &conversation);
    assert_eq!(message.file, Some(FileState::Offered));
    assert_eq!(relay.work(&mut bob, Direction::Down, 1), 0);
    bob.fetch_file(message.number).unwrap();
    relay.down(&mut bob);
    assert_eq!(bob.file(message.number), Ok(data));

    let huge = vec![0; usize::try_from(MAX_FILE).unwrap() + 1];
    let refused = ann.send_file(&conversation, video, &huge, Manner::default());
    assert_eq!(refused, Err(Error::TooLong));
    assert_eq!(bob.fetch_file(9999), Err(Error::NoFile));
}

#[test]
fn a_file_that_is_missing_or_false_can_be_tried_again() {
    let (mut ann, mut bob, mut relay) = (client(), client(), Relay::default());
    let conversation = connect(&mut ann, &mut bob);
    let photo = bytes(PART + 5);
    ann.send_file(&conversation, about(""), &photo, Manner::default())
        .unwrap();
    relay.up(&mut ann);
    deliver(&mut ann, &mut bob);
    relay.work(&mut bob, Direction::Down, 1);

    let second = bob.next_transfer(Direction::Down, &[]).unwrap().unwrap();
    let mut altered = relay.0[&second.part].0.clone();
    altered[7] ^= 1;
    bob.transferred(&second, Outcome::Fetched(altered)).unwrap();
    let message = last(&mut bob, &conversation);
    assert_eq!(message.file, Some(FileState::Gone));
    assert_eq!(bob.file(message.number), Err(Error::NoFile));
    assert_eq!(relay.work(&mut bob, Direction::Down, 1), 0);

    let held = std::mem::take(&mut relay.0);
    bob.fetch_file(message.number).unwrap();
    relay.down(&mut bob);
    assert_eq!(last(&mut bob, &conversation).file, Some(FileState::Gone));
    relay.0 = held;
    bob.fetch_file(message.number).unwrap();
    relay.down(&mut bob);
    assert_eq!(bob.file(message.number), Ok(photo));
}

#[test]
fn one_file_does_not_hold_up_another() {
    let (mut ann, mut bob) = (client(), client());
    let conversation = connect(&mut ann, &mut bob);
    ann.send_file(&conversation, about("one"), b"one", Manner::default())
        .unwrap();
    ann.send_file(&conversation, about("two"), b"two", Manner::default())
        .unwrap();
    let mut next = |skip: &[i64]| ann.next_transfer(Direction::Up, skip).unwrap();
    let first = next(&[]).unwrap();
    let second = next(&[first.message]).unwrap();
    assert!(first.message != second.message && first.part != second.part);
    assert!(next(&[first.message, second.message]).is_none());
}

#[test]
fn a_chat_that_ends_stops_its_files() {
    let (mut ann, mut bob, mut relay) = (client(), client(), Relay::default());
    let conversation = connect(&mut ann, &mut bob);
    ann.send_file(
        &conversation,
        about(""),
        &bytes(2 * PART),
        Manner::default(),
    )
    .unwrap();
    relay.work(&mut ann, Direction::Up, 1);
    let late = ann.next_transfer(Direction::Up, &[]).unwrap().unwrap();
    let queue = chat(&mut bob, &conversation).queue;
    bob.delete_chat(queue).unwrap();
    deliver(&mut bob, &mut ann);
    assert_eq!(relay.work(&mut ann, Direction::Up, 1), 0);
    // The last part was on its way.
    ann.transferred(&late, Outcome::Done).unwrap();
    assert_eq!(ann.unsent(), Ok(0));
    let refused = ann.send_file(&conversation, about(""), b"x", Manner::default());
    assert_eq!(refused, Err(Error::Closed));

    let queue = chat(&mut ann, &conversation).queue;
    ann.delete_chat(queue).unwrap();
    assert!(matches!(ann.transferred(&late, Outcome::Done), Ok(None)));
}

#[test]
fn a_company_cannot_send_files_first() {
    let (mut shop, mut ann) = (client(), client());
    let name: tacita_core::domain::Domain = "shop.example".parse().unwrap();
    let value = tacita_core::domain::record_value(&shop.identity().unwrap());
    let proof = format!("{} {value}", name.record_name());
    shop.become_company(&name, proof.as_bytes()).unwrap();
    let conversation = connect(&mut shop, &mut ann);
    let refused = shop.send_file(&conversation, about("Sale!"), b"x", Manner::default());
    assert_eq!(refused, Err(Error::MustWait));
    ann.send(&conversation, "Hi").unwrap();
    deliver(&mut ann, &mut shop);
    shop.send_file(&conversation, about("Hello"), b"x", Manner::default())
        .unwrap();
    assert_eq!(chat(&mut shop, &conversation).left, Some(4));
}

#[test]
fn stickers_are_kept_once_the_last_used_first() {
    let mut ann = client();
    let keep = |ann: &mut Client, data: &[u8]| ann.keep_sticker(Format::Webp, 512, 300, data);
    keep(&mut ann, b"cat").unwrap();
    keep(&mut ann, b"dog").unwrap();
    let data = |ann: &mut Client| -> Vec<Vec<u8>> {
        let stickers = ann.stickers().unwrap();
        assert!(
            stickers
                .iter()
                .all(|it| (it.width, it.height) == (512, 300))
        );
        stickers
            .iter()
            .map(|it| ann.sticker(it.id).unwrap())
            .collect()
    };
    assert_eq!(data(&mut ann), [b"dog", b"cat"]);
    keep(&mut ann, b"cat").unwrap();
    assert_eq!(data(&mut ann), [b"cat", b"dog"]);
    let cat = ann.stickers().unwrap()[0].id;
    ann.forget_sticker(cat).unwrap();
    assert_eq!(data(&mut ann), [b"dog"]);
    assert_eq!(ann.sticker(cat), Err(Error::NoFile));
    assert_eq!(keep(&mut ann, b""), Err(Error::TooLong));
    assert_eq!(
        keep(&mut ann, &vec![0; MAX_STICKER + 1]),
        Err(Error::TooLong)
    );
}

/// A photo that can be opened once has nothing to show before and nothing to say after.
fn bare() -> About {
    About {
        preview: Vec::new(),
        ..about("")
    }
}

fn once(seconds: u8) -> Manner {
    Manner {
        once: Some(Viewing::from_seconds(seconds)),
        ..Manner::default()
    }
}

#[test]
fn a_photo_to_open_once_can_be_opened_once() {
    let (mut ann, mut bob, mut relay) = (client(), client(), Relay::default());
    let conversation = connect(&mut ann, &mut bob);
    let photo = bytes(PART + 5);
    ann.send_file(&conversation, bare(), &photo, once(3))
        .unwrap();
    // Whoever sends it cannot look at it again either.
    let sending = last(&mut ann, &conversation);
    assert_eq!(sending.file, Some(FileState::Sending(0, 2)));
    assert_eq!(ann.file(sending.number), Err(Error::NoFile));
    assert_eq!(ann.open_once(sending.number), Err(Error::NoFile));
    relay.up(&mut ann);
    let sent = last(&mut ann, &conversation);
    assert!(sent.file.is_none() && sent.waiting);
    assert!(sent.content == Content::Spent(Kind::Photo));

    deliver(&mut ann, &mut bob);
    assert!(!last(&mut ann, &conversation).waiting);
    let arrived = last(&mut bob, &conversation);
    assert!(matches!(&arrived.content, Content::Once(_, viewing) if viewing.seconds() == 3));
    assert_eq!(bob.open_once(arrived.number), Err(Error::NoFile));
    relay.work(&mut bob, Direction::Down, 2);
    // The ordinary ways do not give it.
    assert_eq!(bob.file(arrived.number), Err(Error::NoFile));
    assert_eq!(bob.open_once(arrived.number), Ok(photo));
    assert_eq!(bob.open_once(arrived.number), Err(Error::NoFile));
    let opened = last(&mut bob, &conversation);
    assert!(opened.content == Content::Spent(Kind::Photo) && opened.file.is_none());
    assert_eq!(chat(&mut bob, &conversation).unread, 1);

    // It still has to disappear from the relay.
    assert_eq!(relay.0.len(), 2);
    relay.down(&mut bob);
    assert!(relay.0.is_empty());
    assert_eq!(bob.fetch_file(arrived.number), Err(Error::NoFile));
}

#[test]
fn opening_a_photo_while_it_is_being_erased_loses_nothing() {
    let (mut ann, mut bob, mut relay) = (client(), client(), Relay::default());
    let conversation = connect(&mut ann, &mut bob);
    ann.send_file(&conversation, bare(), &bytes(2 * PART), once(0))
        .unwrap();
    relay.up(&mut ann);
    deliver(&mut ann, &mut bob);
    relay.work(&mut bob, Direction::Down, 2);
    let erasing = bob.next_transfer(Direction::Down, &[]).unwrap().unwrap();
    let number = last(&mut bob, &conversation).number;
    assert!(bob.open_once(number).is_ok());
    let outcome = relay.answer(&erasing);
    bob.transferred(&erasing, outcome).unwrap();
    assert_eq!(relay.0.len(), 1);
    relay.down(&mut bob);
    assert!(relay.0.is_empty());
}

#[test]
fn only_a_bare_photo_can_be_opened_once() {
    let (mut ann, mut bob) = (client(), client());
    let conversation = connect(&mut ann, &mut bob);
    let sticker = About {
        kind: Kind::Sticker,
        format: Format::Webp,
        ..bare()
    };
    for about in [
        about(""),
        About {
            caption: "x".into(),
            ..bare()
        },
        sticker,
    ] {
        let sent = ann.send_file(&conversation, about, b"x", once(0));
        assert_eq!(sent, Err(Error::Malformed));
    }
    assert!(ann.history(&conversation, 1).unwrap().is_empty());
}

#[test]
fn a_photo_can_answer_a_message() {
    let (mut ann, mut bob, mut relay) = (client(), client(), Relay::default());
    let conversation = connect(&mut ann, &mut bob);
    bob.send(&conversation, "Dove sei?").unwrap();
    deliver(&mut bob, &mut ann);
    let answers = Some(last(&mut ann, &conversation).number);
    for once in [None, Some(Viewing::UntilClosed)] {
        ann.send_file(
            &conversation,
            bare(),
            b"here",
            Manner {
                answers,
                once,
                ..Manner::default()
            },
        )
        .unwrap();
        relay.up(&mut ann);
        deliver(&mut ann, &mut bob);
        relay.down(&mut bob);
        let photo = last(&mut bob, &conversation);
        let question = photo.content.answers().unwrap();
        let question = bob.find(&conversation, question).unwrap().unwrap();
        assert!(question.content == Content::Text("Dove sei?".into()));
        assert_eq!(photo.file, Some(FileState::Here));
        if once.is_some() {
            assert_eq!(bob.open_once(photo.number), Ok(b"here".to_vec()));
            // What it answered can still be seen.
            let opened = last(&mut bob, &conversation).content;
            assert_eq!(opened.answers(), photo.content.answers());
            assert!(*opened.body() == Content::Spent(Kind::Photo));
        }
    }
}
