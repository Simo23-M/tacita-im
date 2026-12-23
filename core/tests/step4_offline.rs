//! The phase 1 goal in miniature: two devices talk through a relay although they
//! are never online together, and although the network repeats envelopes. There is
//! nothing new to implement: this passes once steps 1 to 3 do.

use std::collections::HashMap;

use tacita_core::address::{QueueAddress, QueueId};
use tacita_core::delivery::{Envelope, Inbox, Outbox};
use tacita_core::device::{ConversationId, Device};

/// Stores opaque envelopes until the recipient confirms them.
#[derive(Default)]
struct FakeRelay {
    queues: HashMap<QueueId, Vec<Envelope>>,
}

impl FakeRelay {
    fn accept(&mut self, envelope: Envelope) {
        let queue = self.queues.entry(envelope.to.queue()).or_default();
        queue.push(envelope);
    }

    fn fetch(&self, address: &QueueAddress) -> Vec<Envelope> {
        self.queues
            .get(&address.queue())
            .cloned()
            .unwrap_or_default()
    }

    fn clear(&mut self, address: &QueueAddress) {
        self.queues.remove(&address.queue());
    }
}

struct Phone {
    device: Device,
    address: QueueAddress,
    outbox: Outbox,
    inbox: Inbox,
}

impl Phone {
    fn new() -> Self {
        Self {
            device: Device::new().unwrap(),
            address: QueueAddress::new("relay.example", QueueId::random().unwrap()).unwrap(),
            outbox: Outbox::new(),
            inbox: Inbox::new(),
        }
    }

    fn write(&mut self, to: &Phone, id: &ConversationId, text: &str) {
        let payload = self.device.encrypt(id, text.as_bytes()).unwrap();
        self.outbox.push(to.address.clone(), payload).unwrap();
    }

    fn upload(&mut self, relay: &mut FakeRelay, confirmed: bool) {
        let sent: Vec<_> = self.outbox.pending().cloned().collect();
        for envelope in sent {
            let id = envelope.id;
            relay.accept(envelope);
            if confirmed {
                assert!(self.outbox.confirm(id));
            }
        }
    }

    fn download(&mut self, relay: &mut FakeRelay, id: &ConversationId) -> Vec<String> {
        let mut texts = Vec::new();
        for envelope in relay.fetch(&self.address) {
            if self.inbox.is_duplicate(envelope.id) {
                continue;
            }
            let plaintext = self.device.decrypt(id, &envelope.payload).unwrap();
            texts.push(String::from_utf8(plaintext).unwrap());
            self.inbox.mark_processed(envelope.id);
        }
        relay.clear(&self.address);
        texts
    }
}

#[test]
fn two_phones_talk_without_being_online_together() {
    let mut relay = FakeRelay::default();
    let (mut alice, mut bob) = (Phone::new(), Phone::new());

    let key_package = bob.device.key_package().unwrap();
    let (id, welcome) = alice
        .device
        .start_conversation(&bob.device.identity(), &key_package)
        .unwrap();
    bob.device.join(&welcome).unwrap();

    // Alice writes while offline. Her first upload arrives, but the
    // confirmations are lost, so everything is sent again.
    alice.write(&bob, &id, "ciao");
    alice.write(&bob, &id, "ci sei?");
    alice.upload(&mut relay, false);
    alice.upload(&mut relay, true);
    assert_eq!(alice.outbox.pending().count(), 0);

    // Bob comes online later and sees each message once, in order.
    assert_eq!(bob.download(&mut relay, &id), ["ciao", "ci sei?"]);
    assert!(bob.download(&mut relay, &id).is_empty());

    bob.write(&alice, &id, "eccomi");
    bob.upload(&mut relay, true);
    assert_eq!(alice.download(&mut relay, &id), ["eccomi"]);
}
