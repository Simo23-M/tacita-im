//! The phase 1 goal in miniature: two devices talk through a relay although they
//! are never online together, their programs are closed after every step, and the
//! network repeats envelopes.

mod common;

use std::collections::HashMap;
use std::path::PathBuf;

use common::relay;
use tacita_core::address::QueueId;
use tacita_core::client::{Client, Event};
use tacita_core::content::Content;
use tacita_core::delivery::Envelope;
use tacita_core::store::{Secret, Store};

const RELAY: &str = "relay.example";

/// Stores opaque envelopes until the recipient confirms them.
#[derive(Default)]
struct FakeRelay {
    queues: HashMap<QueueId, Vec<Envelope>>,
}

struct Phone {
    database: PathBuf,
}

impl Phone {
    /// Starts the app from what is on the disk. It is closed when dropped.
    fn open(&self) -> Client {
        Client::open(Store::open(&self.database, &Secret::Key([7; 32])).unwrap()).unwrap()
    }

    fn write(&self, text: &str) {
        let mut client = self.open();
        let conversation = client.conversations().unwrap().remove(0);
        client.send(&conversation, text).unwrap();
    }

    fn upload(&self, server: &mut FakeRelay, confirmed: bool) {
        loop {
            let next = self.open().next_to_send(&[]).unwrap();
            let Some(envelope) = next else { return };
            let id = envelope.id;
            let queue = server.queues.entry(envelope.to.queue()).or_default();
            queue.push(envelope);
            if !confirmed {
                return;
            }
            self.open().sent(id).unwrap();
        }
    }

    fn download(&self, server: &mut FakeRelay) -> Vec<String> {
        let mailbox = self.open().mailboxes().unwrap().remove(0);
        let queue = mailbox.address().queue();
        let mut texts = Vec::new();
        for envelope in server.queues.remove(&queue).unwrap_or_default() {
            let event = self.open().receive(queue, envelope.id, &envelope.payload);
            match event.unwrap() {
                Some(Event::Message(_, Content::Text(text))) => texts.push(text),
                Some(Event::Refused(error)) => panic!("{error}"),
                _ => {}
            }
        }
        texts
    }

    fn history(&self) -> Vec<(bool, String)> {
        let mut client = self.open();
        let conversation = client.conversations().unwrap().remove(0);
        let messages = client.history(&conversation, 100).unwrap().into_iter();
        messages
            .map(|message| match message.content {
                Content::Text(text) => (message.outgoing, text),
                _ => panic!("only texts belong in the history"),
            })
            .collect()
    }
}

#[test]
fn two_phones_talk_without_being_online_together() {
    let folder = tempfile::tempdir().unwrap();
    let phone = |name| Phone {
        database: folder.path().join(name),
    };
    let (alice, bob) = (phone("alice"), phone("bob"));
    let mut server = FakeRelay::default();

    let invite = bob.open().invite(&relay(RELAY)).unwrap();
    assert!(bob.open().invites().unwrap() == [invite.clone()]);
    alice.open().accept(&invite, &relay(RELAY)).unwrap();

    // Alice writes while offline. Uploads arrive, but some confirmations are
    // lost, so envelopes are sent again.
    alice.write("ciao");
    alice.write("ci sei?");
    alice.upload(&mut server, false);
    alice.upload(&mut server, false);
    alice.upload(&mut server, true);
    assert_eq!(alice.open().unsent(), Ok(0));

    // Bob comes online later and sees each message once, in order.
    assert_eq!(bob.download(&mut server), ["ciao", "ci sei?"]);
    assert!(bob.download(&mut server).is_empty());
    assert!(bob.open().invites().unwrap().is_empty());

    bob.write("eccomi");
    bob.upload(&mut server, true);
    assert_eq!(alice.download(&mut server), ["eccomi"]);

    let texts = [(true, "ciao"), (true, "ci sei?"), (false, "eccomi")];
    let expected = texts.map(|(outgoing, text)| (outgoing, text.to_owned()));
    assert_eq!(alice.history(), expected);
    assert_eq!(bob.history(), expected.map(|(out, text)| (!out, text)));
}
