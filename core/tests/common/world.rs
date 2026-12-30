//! Several devices, with a relay made of maps.

use std::collections::{HashMap, HashSet, VecDeque};

use tacita_core::address::{QueueAddress, QueueId, RelayAddress};
use tacita_core::client::files::{Direction, Outcome, Work};
use tacita_core::client::{Chat, Client, Event, Message};
use tacita_core::content::Content;
use tacita_core::delivery::Envelope;
use tacita_core::device::Identity;
use tacita_core::media::PartId;
use tacita_core::store::Store;

pub fn relay() -> RelayAddress {
    RelayAddress::new([1; 32], "relay.example").unwrap()
}

/// Devices and the relay between them. Those in `off` neither send nor receive.
#[derive(Default)]
pub struct World {
    pub clients: Vec<Client>,
    pub queues: HashMap<QueueId, VecDeque<Envelope>>,
    pub slots: HashMap<QueueAddress, Vec<u8>>,
    pub parts: HashMap<PartId, Vec<u8>>,
    pub off: HashSet<usize>,
    /// Nothing is received here for now.
    pub late: HashSet<QueueId>,
    pub events: Vec<(usize, Event)>,
}

#[allow(dead_code, reason = "each test file uses some of these")]
impl World {
    pub fn new(devices: usize) -> Self {
        let mut world = Self::default();
        for _ in 0..devices {
            world.add();
        }
        world
    }

    pub fn add(&mut self) -> usize {
        let client = Client::open(Store::in_memory().unwrap()).unwrap();
        self.clients.push(client);
        self.clients.len() - 1
    }

    pub fn connect(&mut self, a: usize, b: usize) {
        let invite = self.clients[a].invite(&relay()).unwrap();
        self.clients[b].accept(&invite, &relay()).unwrap();
        self.run();
    }

    /// `new` becomes a device of the same person as `first`.
    pub fn link(&mut self, first: usize, new: usize) {
        self.enter(first, new);
        self.run();
        assert!(self.clients[new].link_digits().unwrap().is_none());
    }

    /// Everything that the owner has to do.
    pub fn enter(&mut self, first: usize, new: usize) {
        let code = self.clients[first].start_linking(&relay()).unwrap();
        let digits = self.clients[new].link_to(&code, "PC").unwrap();
        self.run();
        let candidate = self.clients[first].candidates().unwrap().pop().unwrap();
        assert_eq!((candidate.code, &*candidate.name), (digits, "PC"));
        self.clients[first]
            .approve(candidate.number, "Telefono")
            .unwrap();
        self.clients[first].stop_linking().unwrap();
    }

    pub fn step(&mut self, device: usize) -> usize {
        if self.off.contains(&device) {
            return 0;
        }
        let client = &mut self.clients[device];
        let mut work = 0;
        for task in client.slot_tasks().unwrap() {
            if let Some(offer) = &task.offer {
                let slot = self.slots.entry(task.slot.clone());
                slot.or_insert(offer.clone());
            }
            let held = self.slots.get(&task.slot).map(Vec::as_slice);
            client.slot_holds(&task, held).unwrap();
            work += 1;
        }
        for direction in [Direction::Up, Direction::Down] {
            while let Some(transfer) = client.next_transfer(direction, &[]).unwrap() {
                let outcome = match &transfer.work {
                    Work::Send(data, _) => {
                        self.parts.insert(transfer.part, data.clone());
                        Outcome::Done
                    }
                    Work::Fetch => match self.parts.get(&transfer.part) {
                        Some(part) => Outcome::Fetched(part.clone()),
                        None => Outcome::Missing,
                    },
                    Work::Erase(_) => {
                        self.parts.remove(&transfer.part);
                        Outcome::Done
                    }
                };
                client.transferred(&transfer, outcome).unwrap();
                work += 1;
            }
        }
        while let Some(envelope) = client.next_to_send(&[]).unwrap() {
            client.sent(envelope.id).unwrap();
            let queue = self.queues.entry(envelope.to.queue()).or_default();
            queue.push_back(envelope);
            work += 1;
        }
        for mailbox in client.mailboxes().unwrap() {
            let queue = mailbox.address().queue();
            if self.late.contains(&queue) {
                continue;
            }
            while let Some(envelope) = self.queues.entry(queue).or_default().pop_front() {
                let event = client.receive(queue, envelope.id, &envelope.payload);
                if let Some(event) = event.unwrap() {
                    self.events.push((device, event));
                }
                work += 1;
            }
        }
        work
    }

    /// Until nobody has anything left to do. Nothing may be refused.
    pub fn run(&mut self) {
        self.run_freely();
        for (device, event) in &self.events {
            if let Event::Refused(error) = event {
                panic!("device {device} refused an envelope: {error}");
            }
        }
    }

    pub fn run_freely(&mut self) {
        self.events.clear();
        while (0..self.clients.len())
            .map(|device| self.step(device))
            .sum::<usize>()
            > 0
        {}
    }

    pub fn person(&mut self, device: usize) -> Identity {
        self.clients[device].person().unwrap()
    }

    /// The chat with someone, as a device sees it. There must be only one.
    pub fn chat(&mut self, device: usize, person: usize) -> Chat {
        let person = self.person(person);
        let client = &mut self.clients[device];
        let mut chats = client.chats().unwrap();
        chats.retain(|chat| {
            let id = chat.conversation.as_ref();
            chat.group.is_none() && id.is_some_and(|id| client.peer(id).unwrap() == person)
        });
        assert_eq!(chats.len(), 1, "chats of device {device}");
        chats.remove(0)
    }

    pub fn group(&mut self, device: usize) -> Chat {
        let mut chats = self.clients[device].chats().unwrap();
        chats.retain(|chat| chat.group.is_some());
        assert_eq!(chats.len(), 1, "groups of device {device}");
        chats.remove(0)
    }

    pub fn write(&mut self, device: usize, person: usize, text: &str) {
        let chat = self.chat(device, person);
        self.clients[device].write(chat.queue, text).unwrap();
    }

    pub fn history(&mut self, device: usize, chat: &Chat) -> Vec<Message> {
        let id = chat.conversation.as_ref().unwrap();
        self.clients[device].history(id, 1000).unwrap()
    }

    /// `>` before those written by the owner of the device. Notes are left out.
    pub fn texts(&mut self, device: usize, chat: &Chat) -> Vec<String> {
        let history = self.history(device, chat).into_iter();
        history
            .filter_map(|message| match message.content.body() {
                Content::Text(text) if message.outgoing => Some(format!(">{text}")),
                Content::Text(text) => Some(text.clone()),
                _ => None,
            })
            .collect()
    }

    pub fn with(&mut self, device: usize, person: usize) -> Vec<String> {
        let chat = self.chat(device, person);
        self.texts(device, &chat)
    }
}
