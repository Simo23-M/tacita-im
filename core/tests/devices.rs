//! Several devices for one person, with a relay made of maps.

use std::collections::{HashMap, HashSet, VecDeque};

use tacita_core::address::{QueueAddress, QueueId, RelayAddress};
use tacita_core::client::files::{Direction, FileState, Manner, Outcome, Work};
use tacita_core::client::groups::GroupChange;
use tacita_core::client::{Chat, Client, Event, Message};
use tacita_core::content::{CallOutcome, Content, Note};
use tacita_core::delivery::Envelope;
use tacita_core::device::Identity;
use tacita_core::invite::{Code, LinkCode};
use tacita_core::media::{About, Format, Kind, PartId, Viewing};
use tacita_core::store::Store;
use tacita_core::{Error, call::CallSecret};

fn relay() -> RelayAddress {
    RelayAddress::new([1; 32], "relay.example").unwrap()
}

/// Devices and the relay between them. Those in `off` neither send nor receive.
#[derive(Default)]
struct World {
    clients: Vec<Client>,
    queues: HashMap<QueueId, VecDeque<Envelope>>,
    slots: HashMap<QueueAddress, Vec<u8>>,
    parts: HashMap<PartId, Vec<u8>>,
    off: HashSet<usize>,
    /// Nothing is received here for now.
    late: HashSet<QueueId>,
    events: Vec<(usize, Event)>,
}

impl World {
    fn new(devices: usize) -> Self {
        let mut world = Self::default();
        for _ in 0..devices {
            world.add();
        }
        world
    }

    fn add(&mut self) -> usize {
        let client = Client::open(Store::in_memory().unwrap()).unwrap();
        self.clients.push(client);
        self.clients.len() - 1
    }

    fn connect(&mut self, a: usize, b: usize) {
        let invite = self.clients[a].invite(&relay()).unwrap();
        self.clients[b].accept(&invite, &relay()).unwrap();
        self.run();
    }

    /// `new` becomes a device of the same person as `first`.
    fn link(&mut self, first: usize, new: usize) {
        self.enter(first, new);
        self.run();
        assert!(self.clients[new].link_digits().unwrap().is_none());
    }

    /// Everything that the owner has to do.
    fn enter(&mut self, first: usize, new: usize) {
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

    fn step(&mut self, device: usize) -> usize {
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
    fn run(&mut self) {
        self.run_freely();
        for (device, event) in &self.events {
            if let Event::Refused(error) = event {
                panic!("device {device} refused an envelope: {error}");
            }
        }
    }

    fn run_freely(&mut self) {
        self.events.clear();
        while (0..self.clients.len())
            .map(|device| self.step(device))
            .sum::<usize>()
            > 0
        {}
    }

    fn person(&mut self, device: usize) -> Identity {
        self.clients[device].person().unwrap()
    }

    /// The chat with someone, as a device sees it. There must be only one.
    fn chat(&mut self, device: usize, person: usize) -> Chat {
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

    fn chat_of_pc(&mut self) -> Chat {
        self.chat(PC, BRUNO)
    }

    fn group(&mut self, device: usize) -> Chat {
        let mut chats = self.clients[device].chats().unwrap();
        chats.retain(|chat| chat.group.is_some());
        assert_eq!(chats.len(), 1, "groups of device {device}");
        chats.remove(0)
    }

    fn write(&mut self, device: usize, person: usize, text: &str) {
        let chat = self.chat(device, person);
        self.clients[device].write(chat.queue, text).unwrap();
    }

    fn history(&mut self, device: usize, chat: &Chat) -> Vec<Message> {
        let id = chat.conversation.as_ref().unwrap();
        self.clients[device].history(id, 1000).unwrap()
    }

    /// `>` before those written by the owner of the device. Notes are left out.
    fn texts(&mut self, device: usize, chat: &Chat) -> Vec<String> {
        let history = self.history(device, chat).into_iter();
        history
            .filter_map(|message| match message.content.body() {
                Content::Text(text) if message.outgoing => Some(format!(">{text}")),
                Content::Text(text) => Some(text.clone()),
                _ => None,
            })
            .collect()
    }

    fn with(&mut self, device: usize, person: usize) -> Vec<String> {
        let chat = self.chat(device, person);
        self.texts(device, &chat)
    }
}

fn photo(caption: &str) -> About {
    About {
        kind: Kind::Photo,
        format: Format::Jpeg,
        width: 640,
        height: 480,
        duration: 0,
        preview: vec![],
        caption: caption.into(),
    }
}

const ANNA: usize = 0;
const BRUNO: usize = 1;
const PC: usize = 2;

/// Anna and Bruno know each other, and Anna has just added her PC.
fn anna_has_two() -> World {
    let mut world = World::new(3);
    world.connect(ANNA, BRUNO);
    world.link(ANNA, PC);
    world
}

#[test]
fn a_new_device_finds_the_chats_and_what_was_said() {
    let mut world = World::new(3);
    world.connect(ANNA, BRUNO);
    world.clients[ANNA].set_profile_name("Anna").unwrap();
    world.clients[BRUNO].set_profile_name("Bruno").unwrap();
    let chat = world.chat(ANNA, BRUNO);
    world.clients[ANNA].rename(chat.queue, "Bru").unwrap();
    world.clients[ANNA].introduce(chat.queue, "Anna").unwrap();
    let id = chat.conversation.unwrap();
    world.clients[ANNA].set_verified(&id, true).unwrap();
    world.write(ANNA, BRUNO, "uno");
    world.run();
    world.write(BRUNO, ANNA, "due");
    world.run();
    world.link(ANNA, PC);

    assert_eq!(world.person(PC), world.person(ANNA));
    assert_ne!(world.clients[PC].identity(), world.clients[ANNA].identity());
    let chat = world.chat(PC, BRUNO);
    assert_eq!((&*chat.name, &*chat.own_name), ("Bru", "Anna"));
    assert!(chat.verified && chat.connected && !chat.closed);
    assert_eq!(chat.unread, 0);
    assert_eq!(world.with(PC, BRUNO), [">uno", "due"]);
    assert_eq!(world.clients[PC].profile().unwrap().name, "Anna");
    let devices = world.clients[PC].devices().unwrap();
    let names: Vec<_> = devices
        .iter()
        .map(|d| (&*d.name, d.first, d.this))
        .collect();
    assert_eq!(names, [("Telefono", true, false), ("PC", false, true)]);

    // From here on every device is worth the same, also with the first one off.
    world.off.insert(ANNA);
    world.write(PC, BRUNO, "tre");
    world.run();
    world.write(BRUNO, ANNA, "quattro");
    world.run();
    assert_eq!(world.with(BRUNO, ANNA), ["uno", ">due", "tre", ">quattro"]);
    let expected = [">uno", "due", ">tre", "quattro"];
    assert_eq!(world.with(PC, BRUNO), expected);
    world.off.clear();
    world.run();
    assert_eq!(world.with(ANNA, BRUNO), expected);
    // Bruno has been told, once.
    let chat = world.chat(BRUNO, ANNA);
    let notes = world.history(BRUNO, &chat).into_iter();
    let notes: Vec<_> = notes
        .filter_map(|message| match message.content {
            Content::Note(note) => Some(note),
            _ => None,
        })
        .collect();
    assert!(notes == [Note::Device(world.person(ANNA), true)]);
}

#[test]
fn both_can_have_several_devices() {
    let mut world = anna_has_two();
    let bruno_pc = world.add();
    world.link(BRUNO, bruno_pc);
    let mut expected = Vec::new();
    for (number, device) in [ANNA, BRUNO, PC, bruno_pc].into_iter().enumerate() {
        let other = if device % 2 == 0 { BRUNO } else { ANNA };
        world.write(device, other, &number.to_string());
        world.run();
        expected.push(number.to_string());
    }
    for (device, other) in [(ANNA, BRUNO), (PC, BRUNO), (BRUNO, ANNA), (bruno_pc, ANNA)] {
        let texts = world.with(device, other);
        let plain: Vec<_> = texts
            .iter()
            .map(|text| text.trim_start_matches('>'))
            .collect();
        assert_eq!(plain, expected, "device {device}");
    }
    let chat = world.chat(PC, BRUNO);
    assert!(
        world
            .history(PC, &chat)
            .iter()
            .all(|message| message.arrived != Some(false))
    );
}

#[test]
fn both_can_add_a_device_at_the_same_moment() {
    // Whose offer wins depends on the identities, so more than once.
    for _ in 0..4 {
        let mut world = World::new(4);
        world.connect(ANNA, BRUNO);
        world.write(ANNA, BRUNO, "uno");
        world.run();
        world.off.extend([BRUNO, 3]);
        world.link(ANNA, PC);
        world.off = HashSet::from([ANNA, PC]);
        world.link(BRUNO, 3);
        world.off.clear();
        world.run();
        for (number, (device, other)) in [(ANNA, BRUNO), (PC, BRUNO), (BRUNO, ANNA), (3, ANNA)]
            .into_iter()
            .enumerate()
        {
            world.write(device, other, &number.to_string());
            world.run();
        }
        assert_eq!(world.with(PC, BRUNO), [">uno", ">0", ">1", "2", "3"]);
        assert_eq!(world.with(3, ANNA), ["uno", "0", "1", ">2", ">3"]);
    }
}

#[test]
fn nothing_is_lost_while_the_other_side_does_not_answer() {
    let mut world = World::new(3);
    world.connect(ANNA, BRUNO);
    world.off.insert(BRUNO);
    world.link(ANNA, PC);
    // The chat is still between two devices, but the PC follows it.
    world.write(ANNA, BRUNO, "uno");
    world.run();
    assert_eq!(world.with(PC, BRUNO), [">uno"]);
    // What it writes waits.
    assert!(!world.chat(PC, BRUNO).connected);
    world.write(PC, BRUNO, "due");
    world.run();
    world.off.clear();
    world.run();
    world.write(BRUNO, ANNA, "tre");
    world.run();
    for device in [ANNA, PC] {
        assert_eq!(world.with(device, BRUNO), [">uno", ">due", "tre"]);
    }
    assert_eq!(world.with(BRUNO, ANNA), ["uno", "due", ">tre"]);
}

#[test]
fn chats_and_groups_begin_on_any_device() {
    let mut world = anna_has_two();
    let carla = world.add();
    world.connect(PC, carla);
    // For Carla it is Anna, whichever device she has met.
    assert_eq!(world.chat(carla, ANNA).peer_name, "");
    world.write(ANNA, carla, "sono sempre io");
    world.run();
    assert_eq!(world.with(carla, ANNA), ["sono sempre io"]);
    assert_eq!(world.with(PC, carla), [">sono sempre io"]);
    let (hers, theirs) = (world.chat(PC, carla), world.chat(carla, ANNA));
    let shown = world.clients[PC].comparison(hers.conversation.as_ref().unwrap());
    let id = theirs.conversation.as_ref().unwrap();
    assert!(world.clients[carla].compare(id, &shown.unwrap()).unwrap());

    let queue = world.clients[PC]
        .create_group(&relay(), "Gita", "Anna")
        .unwrap();
    let contact = world.chat(PC, BRUNO).conversation.unwrap();
    world.clients[PC].invite_to_group(queue, &contact).unwrap();
    world.run();
    let chat = world.chat(BRUNO, ANNA);
    let invite = world.history(BRUNO, &chat).pop().unwrap().content;
    let Content::GroupInvite(group, _) = invite else {
        panic!("no invite");
    };
    world.clients[BRUNO].join_group(&group, "Bruno").unwrap();
    world.run();
    for device in [ANNA, PC, BRUNO] {
        let chat = world.group(device);
        assert!(chat.connected);
        world.clients[device]
            .write(chat.queue, &device.to_string())
            .unwrap();
        world.run();
    }
    for device in [ANNA, PC, BRUNO] {
        let chat = world.group(device);
        assert_eq!(chat.group.as_deref(), Some("Gita"));
        let texts = world.texts(device, &chat);
        let ours = [">0", ">2", "1"];
        assert_eq!(
            texts,
            if device == BRUNO {
                ["0", "2", ">1"]
            } else {
                ours
            }
        );
        // Two people, however many devices they have.
        let group = world.clients[device].group(chat.queue).unwrap();
        let people: Vec<_> = group.people.iter().map(|p| (&*p.name, p.admin)).collect();
        assert_eq!(people.len(), 2);
        assert!(people.contains(&("Anna", true)) && people.contains(&("Bruno", false)));
    }

    // Any device of an administrator can change it.
    let queue = world.group(ANNA).queue;
    let bruno = world.person(BRUNO);
    let change = GroupChange::Admin(bruno, true);
    world.clients[ANNA].change_group(queue, &change).unwrap();
    world.run();
    // Leaving is for all of them.
    world.clients[ANNA].delete_chat(queue).unwrap();
    world.run();
    assert!(
        world.clients[PC]
            .chats()
            .unwrap()
            .iter()
            .all(|c| c.group.is_none())
    );
    let queue = world.group(BRUNO).queue;
    let group = world.clients[BRUNO].group(queue).unwrap();
    assert_eq!(group.people.iter().filter(|p| p.member).count(), 1);
}

#[test]
fn a_group_from_before_is_there_with_its_messages() {
    let mut world = World::new(3);
    world.connect(ANNA, BRUNO);
    let queue = world.clients[BRUNO]
        .create_group(&relay(), "Gita", "Bruno")
        .unwrap();
    let contact = world.chat(BRUNO, ANNA).conversation.unwrap();
    world.clients[BRUNO]
        .invite_to_group(queue, &contact)
        .unwrap();
    world.run();
    let chat = world.chat(ANNA, BRUNO);
    let Content::GroupInvite(group, _) = world.history(ANNA, &chat).pop().unwrap().content else {
        panic!("no invite");
    };
    world.clients[ANNA].join_group(&group, "Anna").unwrap();
    world.run();
    world.clients[BRUNO].write(queue, "ciao").unwrap();
    world.run();
    // Anna is not an administrator, but her own devices are her business.
    world.link(ANNA, PC);
    let chat = world.group(PC);
    assert_eq!(world.texts(PC, &chat), ["ciao"]);
    let sender = world.history(PC, &chat).pop().unwrap().sender;
    assert!(sender == Some(world.person(BRUNO)));
    world.clients[PC].write(chat.queue, "eccomi").unwrap();
    world.run();
    let chat = world.group(BRUNO);
    assert_eq!(world.texts(BRUNO, &chat), [">ciao", "eccomi"]);
    let last = world.history(BRUNO, &chat).pop().unwrap();
    assert!(last.sender == Some(world.person(ANNA)));
}

#[test]
fn what_is_done_on_one_is_done_on_all() {
    let mut world = anna_has_two();
    world.write(BRUNO, ANNA, "ciao");
    world.run();
    assert_eq!(
        (world.chat(ANNA, BRUNO).unread, world.chat(PC, BRUNO).unread),
        (1, 1)
    );
    let queue = world.chat(PC, BRUNO).queue;
    world.clients[PC].mark_read(queue).unwrap();
    world.clients[PC].rename(queue, "Bru").unwrap();
    world.clients[PC].set_profile_name("Anna").unwrap();
    world.clients[PC].set_profile_picture(&[1, 2, 3]).unwrap();
    world.clients[PC].set_receipts(false).unwrap();
    world.run();
    let chat = world.chat(ANNA, BRUNO);
    assert_eq!((chat.unread, &*chat.name), (0, "Bru"));
    let profile = world.clients[ANNA].profile().unwrap();
    assert!(profile == world.clients[PC].profile().unwrap());
    assert_eq!(
        (&*profile.name, &*profile.picture),
        ("Anna", &[1, 2, 3][..])
    );
    let chat = world.chat(BRUNO, ANNA);
    assert_eq!(chat.peer_name, "Anna");
    assert!(chat.picture.is_some());

    world.clients[ANNA].set_profile_name("Annina").unwrap();
    world.run();
    assert_eq!(world.chat(BRUNO, ANNA).peer_name, "Annina");
    assert_eq!(world.chat(PC, BRUNO).own_name, "Annina");

    let id = world.chat(PC, BRUNO).conversation.unwrap();
    world.clients[PC].set_verified(&id, true).unwrap();
    world.run();
    assert!(world.chat(ANNA, BRUNO).verified);
    world.clients[PC].block(queue).unwrap();
    world.run();
    assert!(world.chat(ANNA, BRUNO).blocked && world.chat(BRUNO, ANNA).closed);
    let queue = world.chat(ANNA, BRUNO).queue;
    world.clients[ANNA].delete_chat(queue).unwrap();
    world.run();
    assert!(world.clients[PC].chats().unwrap().is_empty());
}

#[test]
fn files_reach_every_device() {
    let mut world = anna_has_two();
    let data: Vec<u8> = (0..200_000).map(|n: u32| n.to_le_bytes()[0]).collect();
    let about = || photo("al mare");
    for (from, other) in [(PC, BRUNO), (BRUNO, ANNA)] {
        let id = world.chat(from, other).conversation.unwrap();
        let client = &mut world.clients[from];
        client
            .send_file(&id, about(), &data, Manner::default())
            .unwrap();
        world.run();
    }
    for (device, other) in [(ANNA, BRUNO), (PC, BRUNO), (BRUNO, ANNA)] {
        let chat = world.chat(device, other);
        let messages = world.history(device, &chat);
        let files: Vec<_> = messages.iter().filter(|m| m.file.is_some()).collect();
        assert_eq!(files.len(), 2, "device {device}");
        for message in files {
            assert_eq!(message.file, Some(FileState::Here));
            assert!(world.clients[device].file(message.number).unwrap() == data);
        }
    }
}

#[test]
fn a_photo_to_open_once_is_opened_once_by_the_person() {
    let mut world = anna_has_two();
    let id = world.chat(BRUNO, ANNA).conversation.unwrap();
    let about = photo("");
    let manner = Manner {
        once: Some(Viewing::from_seconds(3)),
        ..Manner::default()
    };
    world.clients[BRUNO]
        .send_file(&id, about, &[1, 2, 3], manner)
        .unwrap();
    world.run();
    let number = |world: &mut World, device| {
        let chat = world.chat(device, BRUNO);
        world.history(device, &chat).pop().unwrap().number
    };
    let (phone, pc) = (number(&mut world, ANNA), number(&mut world, PC));
    assert_eq!(world.clients[PC].open_once(pc).unwrap(), [1, 2, 3]);
    world.run();
    assert_eq!(world.clients[ANNA].open_once(phone), Err(Error::NoFile));
}

#[test]
fn a_call_rings_everywhere_and_is_answered_once() {
    let mut world = anna_has_two();
    let id = world.chat(BRUNO, ANNA).conversation.unwrap();
    let secret = CallSecret::new().unwrap();
    let call = world.clients[BRUNO].start_call(&id, &secret).unwrap();
    world.run();
    let mut ringing: Vec<_> = (world.events.iter())
        .filter_map(|(device, event)| match event {
            Event::Call(_, call) => Some((*device, call.record)),
            _ => None,
        })
        .collect();
    ringing.sort_unstable();
    let [(ANNA, phone), (PC, pc)] = ringing[..] else {
        panic!("{} are ringing", ringing.len());
    };
    world.clients[PC].call_answered(pc).unwrap();
    world.run();
    let stops = |(device, event): &(usize, Event)| {
        *device == ANNA && matches!(event, Event::CallElsewhere(_, record) if *record == phone)
    };
    assert!(world.events.iter().any(stops));
    let outcome = CallOutcome::Answered(5);
    world.clients[PC].call_ended(pc, outcome).unwrap();
    world.clients[BRUNO].call_ended(call, outcome).unwrap();
    // The phone may give up only now.
    world.clients[ANNA]
        .call_ended(phone, CallOutcome::Unanswered)
        .unwrap();
    world.run();
    let chat = world.chat(ANNA, BRUNO);
    let last = world.history(ANNA, &chat).pop().unwrap();
    assert!(last.content == Content::CallRecord(outcome));
    assert_eq!(chat.unread, 0);
}

#[test]
fn the_news_can_arrive_before_what_they_are_about() {
    let mut world = anna_has_two();
    let id = world.chat(BRUNO, ANNA).conversation.unwrap();
    let before = {
        let pc = world.chat_of_pc();
        world.history(PC, &pc).len()
    };
    let queue = world.chat_of_pc().queue;
    world.late.insert(queue);
    let call = |world: &mut World| {
        let secret = CallSecret::new().unwrap();
        world.clients[BRUNO].start_call(&id, &secret).unwrap();
        world.run();
        let phone = world.chat(ANNA, BRUNO);
        world.history(ANNA, &phone).pop().unwrap().number
    };
    let declined = call(&mut world);
    let outcome = CallOutcome::Declined;
    world.clients[ANNA].call_ended(declined, outcome).unwrap();
    let crossed = call(&mut world);
    world.clients[ANNA].forget_call(crossed).unwrap();
    let manner = Manner {
        once: Some(Viewing::from_seconds(3)),
        ..Manner::default()
    };
    world.clients[BRUNO]
        .send_file(&id, photo(""), &[1, 2, 3], manner)
        .unwrap();
    world.run();
    let phone = world.chat(ANNA, BRUNO);
    let once = world.history(ANNA, &phone).pop().unwrap().number;
    assert_eq!(world.clients[ANNA].open_once(once).unwrap(), [1, 2, 3]);
    world.clients[ANNA].mark_read(phone.queue).unwrap();
    world.run();
    let pc = world.chat_of_pc();
    assert_eq!(world.history(PC, &pc).len(), before);

    world.late.clear();
    world.run();
    let rings =
        |(device, event): &(usize, Event)| *device == PC && matches!(event, Event::Call(..));
    assert!(!world.events.iter().any(rings));
    let pc = world.chat_of_pc();
    assert_eq!(pc.unread, 0);
    let new = world.history(PC, &pc).split_off(before);
    assert_eq!(new.len(), 2);
    assert!(new[0].content == Content::CallRecord(outcome));
    assert_eq!(
        world.clients[PC].open_once(new[1].number),
        Err(Error::NoFile)
    );
}

#[test]
fn a_removed_device_is_out_of_everything() {
    let mut world = anna_has_two();
    let carla = world.add();
    world.connect(PC, carla);
    let queue = world.clients[ANNA]
        .create_group(&relay(), "Gita", "Anna")
        .unwrap();
    world.run();
    let pc = world.clients[PC].identity().unwrap();
    let phone = world.clients[ANNA].identity().unwrap();
    assert_eq!(world.clients[PC].unlink(&phone), Err(Error::NotFirst));
    assert_eq!(world.clients[ANNA].unlink(&phone), Err(Error::NotFirst));

    // Whoever has stolen it keeps it off.
    world.off.insert(PC);
    world.clients[ANNA].unlink(&pc).unwrap();
    world.run();
    assert!(world.clients[ANNA].devices().unwrap().is_empty());
    world.write(BRUNO, ANNA, "segreto");
    world.write(carla, ANNA, "anche questo");
    world.clients[ANNA].write(queue, "e questo").unwrap();
    world.run();
    assert_eq!(world.with(ANNA, BRUNO), ["segreto"]);
    assert_eq!(world.with(ANNA, carla), ["anche questo"]);

    let chat = world.chat(PC, carla);
    world.clients[PC].write(chat.queue, "sono Anna").unwrap();
    world.off.clear();
    world.run_freely();
    assert!(world.clients[PC].is_unlinked().unwrap());
    assert!(!world.clients[ANNA].is_unlinked().unwrap());
    let unlinked = |(device, event): &(usize, Event)| *device == PC && *event == Event::Unlinked;
    assert!(world.events.iter().any(unlinked));
    for chat in world.clients[PC].chats().unwrap() {
        assert!(chat.closed);
        assert!(
            world
                .texts(PC, &chat)
                .iter()
                .all(|text| text.starts_with('>'))
        );
    }
    assert_eq!(world.with(carla, ANNA), [">anche questo"]);

    // The others go on.
    world.write(ANNA, carla, "ciao");
    world.run();
    assert_eq!(world.with(carla, ANNA), [">anche questo", "ciao"]);
}

#[test]
fn three_devices_hear_of_each_other() {
    let mut world = anna_has_two();
    let tablet = world.add();
    world.write(PC, BRUNO, "uno");
    world.run();
    world.link(ANNA, tablet);
    assert_eq!(world.clients[PC].devices().unwrap().len(), 3);
    world.write(tablet, BRUNO, "due");
    world.run();
    for device in [ANNA, PC, tablet] {
        assert_eq!(
            world.with(device, BRUNO),
            [">uno", ">due"],
            "device {device}"
        );
    }
    let unlinked = world.clients[PC].identity().unwrap();
    world.clients[ANNA].unlink(&unlinked).unwrap();
    world.run();
    world.write(BRUNO, ANNA, "tre");
    world.run();
    assert_eq!(world.with(tablet, BRUNO), [">uno", ">due", "tre"]);
}

#[test]
fn a_long_history_arrives_whole() {
    let mut world = World::new(3);
    world.connect(ANNA, BRUNO);
    let long = "x".repeat(1000);
    for number in 0..120 {
        world.write(ANNA, BRUNO, &format!("{number} {long}"));
    }
    world.run();
    world.link(ANNA, PC);
    assert_eq!(world.with(PC, BRUNO).len(), 120);
    assert!(world.with(PC, BRUNO) == world.with(ANNA, BRUNO));
}

#[test]
fn only_the_first_device_lets_others_in_and_only_new_ones() {
    let mut world = anna_has_two();
    assert_eq!(
        world.clients[PC].start_linking(&relay()),
        Err(Error::NotFirst)
    );
    let code = world.clients[ANNA].start_linking(&relay()).unwrap();
    assert!(code.to_string().parse::<LinkCode>().unwrap() == code);
    assert!(Code::find(&code.to_string()).unwrap() == Code::Link(code.clone()));
    // Bruno has a chat, which would become Anna's.
    assert_eq!(
        world.clients[BRUNO].link_to(&code, "x"),
        Err(Error::InUseAlready)
    );

    // Whoever presents itself waits, and without a yes nothing happens.
    let stranger = world.add();
    world.clients[stranger].link_to(&code, "x").unwrap();
    world.run();
    let candidate = world.clients[ANNA].candidates().unwrap().pop().unwrap();
    world.clients[ANNA].refuse(candidate.number).unwrap();
    world.run();
    assert!(world.clients[stranger].link_digits().unwrap().is_some());
    assert!(world.clients[stranger].devices().unwrap().is_empty());
    assert_eq!(world.clients[ANNA].devices().unwrap().len(), 2);
    // They can change their mind and use it for themselves.
    world.clients[stranger].cancel_link().unwrap();
    world.clients[stranger].invite(&relay()).unwrap();

    // Once closed, the code is worth nothing.
    world.clients[ANNA].stop_linking().unwrap();
    let late = world.add();
    world.clients[late].link_to(&code, "x").unwrap();
    world.run();
    assert!(world.clients[ANNA].candidates().unwrap().is_empty());

    for _ in 0..3 {
        let device = world.add();
        world.link(ANNA, device);
    }
    let full = world.clients[ANNA].start_linking(&relay());
    assert_eq!(full, Err(Error::TooManyDevices));
}
