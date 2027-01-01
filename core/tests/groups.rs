//! Groups, with a relay made of two maps.

use std::collections::{HashMap, VecDeque};

use tacita_core::address::{QueueAddress, QueueId, RelayAddress};
use tacita_core::call::RoomId;
use tacita_core::client::files::{Direction, Manner, Outcome, Work};
use tacita_core::client::groups::{Group, GroupChange, Person, SlotTask};
use tacita_core::client::{Client, Event, Message};
use tacita_core::content::{Content, Note, PastGroupCall};
use tacita_core::delivery::{Envelope, EnvelopeId};
use tacita_core::device::{ConversationId, Identity};
use tacita_core::media::{About, Format, Kind};
use tacita_core::store::Store;
use tacita_core::{Error, Result};

fn relay() -> RelayAddress {
    RelayAddress::new([1; 32], "relay.example").unwrap()
}

/// People and the relay between them. Person 0 has a chat with each of the others.
struct World {
    clients: Vec<Client>,
    queues: HashMap<QueueId, VecDeque<Envelope>>,
    slots: HashMap<QueueAddress, Vec<u8>>,
}

const NAMES: [&str; 5] = ["Anna", "Bruno", "Carla", "Dario", "Elena"];

impl World {
    fn new(people: usize) -> Self {
        let client = |_| Client::open(Store::in_memory().unwrap()).unwrap();
        let mut world = Self {
            clients: (0..people).map(client).collect(),
            queues: HashMap::new(),
            slots: HashMap::new(),
        };
        for other in 1..people {
            world.connect(0, other);
        }
        world
    }

    fn connect(&mut self, a: usize, b: usize) {
        let invite = self.clients[a].invite(&relay()).unwrap();
        self.clients[b].accept(&invite, &relay()).unwrap();
        self.run();
    }

    fn me(&mut self, person: usize) -> Identity {
        self.clients[person].identity().unwrap()
    }

    /// The chat between two people, as `from` sees it.
    fn chat(&mut self, from: usize, to: usize) -> ConversationId {
        let to = self.me(to);
        let client = &mut self.clients[from];
        let chats = client.chats().unwrap().into_iter();
        let mut chats = chats.filter(|chat| chat.group.is_none() && !chat.closed);
        chats
            .find_map(|chat| {
                chat.conversation
                    .filter(|id| client.peer(id).unwrap() == to)
            })
            .unwrap()
    }

    fn send_all(&mut self, person: usize) -> usize {
        let mut sent = 0;
        while let Some(envelope) = self.clients[person].next_to_send(&[]).unwrap() {
            let queue = envelope.to.queue();
            self.clients[person].sent(envelope.id).unwrap();
            self.queues.entry(queue).or_default().push_back(envelope);
            sent += 1;
        }
        sent
    }

    /// Receives up to `limit` envelopes, and expects none to be refused.
    fn receive(&mut self, person: usize, limit: usize) -> usize {
        let mut received = 0;
        for mailbox in self.clients[person].mailboxes().unwrap() {
            let queue = mailbox.address().queue();
            while received < limit
                && let Some(envelope) = self.queues.entry(queue).or_default().pop_front()
            {
                let client = &mut self.clients[person];
                let event = client.receive(queue, envelope.id, &envelope.payload);
                if let Some(Event::Refused(error)) = event.unwrap() {
                    panic!("{} refused an envelope: {error}", NAMES[person]);
                }
                received += 1;
            }
        }
        received
    }

    fn use_slot(&mut self, person: usize, task: &SlotTask) {
        let slot = task.slot.clone();
        if let Some(offer) = &task.offer {
            self.slots.entry(slot.clone()).or_insert(offer.clone());
        }
        let held = self.slots.get(&slot).map(Vec::as_slice);
        self.clients[person].slot_holds(task, held).unwrap();
    }

    fn use_slots(&mut self, person: usize) -> usize {
        let tasks = self.clients[person].slot_tasks().unwrap();
        for task in &tasks {
            self.use_slot(person, task);
        }
        tasks.len()
    }

    /// Until nobody has anything left to do.
    fn run(&mut self) {
        loop {
            let mut work = 0;
            for person in 0..self.clients.len() {
                work += self.use_slots(person);
                work += self.send_all(person);
                work += self.receive(person, usize::MAX);
            }
            if work == 0 {
                return;
            }
        }
    }

    /// `from` invites `to`, who accepts.
    fn add(&mut self, group: &ConversationId, from: usize, to: usize) {
        self.ask(group, from, to);
        self.run();
        self.clients[to].join_group(group, NAMES[to]).unwrap();
        self.run();
    }

    fn ask(&mut self, group: &ConversationId, from: usize, to: usize) {
        let (queue, chat) = (self.queue(from, group), self.chat(from, to));
        self.clients[from].invite_to_group(queue, &chat).unwrap();
    }

    fn queue(&mut self, person: usize, group: &ConversationId) -> QueueId {
        let mut chats = self.clients[person].chats().unwrap().into_iter();
        let chat = chats.find(|chat| chat.conversation.as_ref() == Some(group));
        chat.unwrap().queue
    }

    fn group(&mut self, person: usize, group: &ConversationId) -> Group {
        let queue = self.queue(person, group);
        self.clients[person].group(queue).unwrap()
    }

    /// The names of the current members, those of administrators with a star.
    fn members(&mut self, person: usize, group: &ConversationId) -> Vec<String> {
        let people = self.group(person, group).people.into_iter();
        let mut names: Vec<_> = people
            .filter(|person| person.member)
            .map(|p| format!("{}{}", p.name, if p.admin { "*" } else { "" }))
            .collect();
        names.sort();
        names
    }

    fn change(&mut self, person: usize, group: &ConversationId, change: GroupChange) -> Result<()> {
        let queue = self.queue(person, group);
        self.clients[person].change_group(queue, &change)
    }

    fn texts(&mut self, person: usize, group: &ConversationId) -> Vec<String> {
        let history = self.clients[person].history(group, 1000).unwrap();
        let text = |message: tacita_core::client::Message| match message.content {
            Content::Text(text) => Some(text),
            _ => None,
        };
        history.into_iter().filter_map(text).collect()
    }

    fn notes(&mut self, person: usize, group: &ConversationId) -> Vec<Note> {
        let history = self.clients[person].history(group, 1000).unwrap();
        let note = |message: tacita_core::client::Message| match message.content {
            Content::Note(note) => Some(note),
            _ => None,
        };
        history.into_iter().filter_map(note).collect()
    }

    fn unread(&mut self, person: usize, group: &ConversationId) -> u32 {
        let mut chats = self.clients[person].chats().unwrap().into_iter();
        let chat = chats.find(|chat| chat.conversation.as_ref() == Some(group));
        chat.unwrap().unread
    }

    fn closed(&mut self, person: usize, group: &ConversationId) -> bool {
        let mut chats = self.clients[person].chats().unwrap().into_iter();
        let chat = chats.find(|chat| chat.conversation.as_ref() == Some(group));
        chat.unwrap().closed
    }
}

/// A group created by person 0, with everyone in it.
fn group_of(people: usize) -> (World, ConversationId) {
    let mut world = World::new(people);
    let group = create(&mut world);
    for person in 1..people {
        world.add(&group, 0, person);
    }
    (world, group)
}

fn create(world: &mut World) -> ConversationId {
    let created = world.clients[0].create_group(&relay(), " Gita\n ", NAMES[0]);
    let queue = created.unwrap();
    let mut chats = world.clients[0].chats().unwrap().into_iter();
    let chat = chats.find(|chat| chat.queue == queue).unwrap();
    assert!(chat.group.as_deref() == Some("Gita") && chat.connected);
    chat.conversation.unwrap()
}

#[test]
fn everyone_reads_what_anyone_writes_and_knows_who_wrote_it() {
    let (mut world, group) = group_of(3);
    for (person, name) in NAMES.iter().enumerate().take(3) {
        let text = format!("from {name}");
        world.clients[person].send(&group, &text).unwrap();
        world.run();
    }
    let identities: Vec<_> = (0..3).map(|person| world.me(person)).collect();
    for person in 0..3 {
        assert_eq!(world.members(person, &group), ["Anna*", "Bruno", "Carla"]);
        let texts = world.texts(person, &group);
        assert_eq!(texts, ["from Anna", "from Bruno", "from Carla"]);
        let history = world.clients[person].history(&group, 100).unwrap();
        let messages = history
            .into_iter()
            .filter(|m| matches!(m.content, Content::Text(_)));
        for (author, message) in messages.enumerate() {
            assert_eq!(message.outgoing, author == person);
            let sender = (author != person).then(|| identities[author].clone());
            assert_eq!(message.sender, sender);
            assert!(!message.waiting);
        }
    }
    // The first two were written by others. Notes do not count.
    let chats = world.clients[2].chats().unwrap();
    let unread = chats.iter().find(|chat| chat.group.is_some());
    assert_eq!(unread.unwrap().unread, 2);
}

#[test]
fn people_join_only_if_they_accept() {
    let mut world = World::new(3);
    let group = create(&mut world);
    world.ask(&group, 0, 1);
    world.run();
    assert_eq!(world.members(0, &group), ["Anna*"]);
    assert_eq!(world.group(0, &group).invited.len(), 1);
    let chat = world.chat(1, 0);
    let last = world.clients[1].history(&chat, 1).unwrap().pop().unwrap();
    assert!(last.content == Content::GroupInvite(group.clone(), "Gita".into()));

    assert!(world.clients[1].can_join(&group).unwrap());
    assert!(!world.clients[2].can_join(&group).unwrap());
    let stranger = world.clients[2].join_group(&group, "Carla");
    assert_eq!(stranger, Err(Error::UnknownConversation));
    let queue = world.clients[1].join_group(&group, "Bruno").unwrap();
    assert!(!world.clients[1].can_join(&group).unwrap());
    // It is in the list at once, but nothing can be written yet.
    let chats = world.clients[1].chats().unwrap();
    let chat = chats.iter().find(|chat| chat.queue == queue).unwrap();
    assert!(chat.group.as_deref() == Some("Gita") && chat.conversation.is_none());
    assert!(world.clients[1].invites().unwrap().is_empty());
    assert!(world.clients[1].group(queue).unwrap().people.is_empty());
    assert_eq!(
        world.clients[1].join_group(&group, "Bruno"),
        Err(Error::AlreadyMember)
    );

    world.run();
    assert_eq!(world.members(1, &group), ["Anna*", "Bruno"]);
    assert!(world.group(0, &group).invited.is_empty());
    let bruno = world.me(1);
    assert!(world.notes(1, &group) == [Note::Added(bruno.clone())]);
    assert!(world.notes(0, &group) == [Note::Created, Note::Added(bruno)]);
}

#[test]
fn a_cancelled_invite_does_not_work() {
    let mut world = World::new(2);
    let group = create(&mut world);
    world.ask(&group, 0, 1);
    world.run();
    let (queue, chat) = (world.queue(0, &group), world.chat(0, 1));
    world.clients[0].cancel_group_invite(queue, &chat).unwrap();
    world.clients[1].join_group(&group, "Bruno").unwrap();
    world.send_all(1);
    let mailbox = world.queues.iter_mut().find(|(_, q)| !q.is_empty());
    let (&queue, envelopes) = mailbox.unwrap();
    let join = envelopes.pop_front().unwrap();
    let event = world.clients[0].receive(queue, join.id, &join.payload);
    assert!(event == Ok(Some(Event::Refused(Error::Rejected))));
    world.run();
    assert_eq!(world.members(0, &group), ["Anna*"]);
}

#[test]
fn only_administrators_change_the_group() {
    let (mut world, group) = group_of(4);
    let (anna, carla) = (world.me(0), world.me(2));
    for change in [
        GroupChange::Rename("Mia".into()),
        GroupChange::Open(true),
        GroupChange::Admin(carla.clone(), true),
        GroupChange::Remove(carla.clone()),
    ] {
        assert_eq!(world.change(1, &group, change), Err(Error::NotAllowed));
    }
    let last = GroupChange::Admin(anna.clone(), false);
    assert_eq!(world.change(0, &group, last.clone()), Err(Error::LastAdmin));

    let (rename, appoint) = (
        GroupChange::Rename("Mare".into()),
        GroupChange::Admin(carla.clone(), true),
    );
    world.change(0, &group, rename).unwrap();
    world.change(0, &group, appoint).unwrap();
    assert!(world.group(0, &group).changing);
    world.run();
    let everyone = ["Anna*", "Bruno", "Carla*", "Dario"];
    for person in 0..4 {
        assert_eq!(world.members(person, &group), everyone);
        let shown = world.group(person, &group);
        assert!(shown.name == "Mare" && !shown.changing);
    }

    // The new administrator can even dismiss who created the group.
    world.change(2, &group, last).unwrap();
    world.run();
    let everyone = ["Anna", "Bruno", "Carla*", "Dario"];
    assert_eq!(world.members(3, &group), everyone);
    let refused = world.change(0, &group, GroupChange::Open(true));
    assert_eq!(refused, Err(Error::NotAllowed));
    let notes = world.notes(3, &group);
    let expected = [
        Note::Renamed("Mare".into()),
        Note::Admin(carla, true),
        Note::Admin(anna, false),
    ];
    assert!(notes[1..] == expected);
}

#[test]
fn administrators_can_let_everyone_add_people() {
    let mut world = World::new(4);
    let group = create(&mut world);
    world.add(&group, 0, 1);
    world.connect(1, 2);
    let (queue, carla) = (world.queue(1, &group), world.chat(1, 2));
    let refused = world.clients[1].invite_to_group(queue, &carla);
    assert_eq!(refused, Err(Error::NotAllowed));

    world.change(0, &group, GroupChange::Open(true)).unwrap();
    world.run();
    world.add(&group, 1, 2);
    for person in 0..3 {
        assert_eq!(world.members(person, &group), ["Anna*", "Bruno", "Carla"]);
    }

    // An invite sent while it was allowed is no use later.
    world.connect(1, 3);
    world.ask(&group, 1, 3);
    world.run();
    world.change(0, &group, GroupChange::Open(false)).unwrap();
    world.run();
    world.clients[3].join_group(&group, "Dario").unwrap();
    world.run();
    assert_eq!(world.members(0, &group), ["Anna*", "Bruno", "Carla"]);
}

#[test]
fn who_is_removed_reads_nothing_more() {
    let (mut world, group) = group_of(3);
    let bruno = world.me(1);
    world.clients[2].send(&group, "before").unwrap();
    world.run();
    let remove = GroupChange::Remove(bruno.clone());
    world.change(0, &group, remove).unwrap();
    world.run();
    world.clients[0].send(&group, "after").unwrap();
    world.run();
    assert_eq!(world.texts(1, &group), ["before"]);
    assert_eq!(world.texts(2, &group), ["before", "after"]);
    assert!(world.closed(1, &group));
    assert_eq!(
        world.clients[1].send(&group, "still here"),
        Err(Error::Closed)
    );
    assert_eq!(
        world.clients[1].send_file(&group, photo(), b"still here", Manner::default()),
        Err(Error::Closed)
    );
    assert_eq!(world.members(2, &group), ["Anna*", "Carla"]);
    // Their name remains next to their messages.
    let people = world.group(2, &group).people;
    let gone = |person: &&Person| person.identity == bruno && !person.member;
    assert!(
        people
            .iter()
            .any(|person| gone(&person) && person.name == "Bruno")
    );
    assert!(world.notes(1, &group).last() == Some(&Note::Removed(bruno)));

    // To come back they need a new invite, and no trace of the old membership.
    world.ask(&group, 0, 1);
    world.run();
    let again = world.clients[1].join_group(&group, "Bruno");
    assert_eq!(again, Err(Error::AlreadyMember));
    let queue = world.queue(1, &group);
    world.clients[1].delete_chat(queue).unwrap();
    world.clients[1].join_group(&group, "Bruno").unwrap();
    world.run();
    assert_eq!(world.members(1, &group), ["Anna*", "Bruno", "Carla"]);
}

#[test]
fn who_leaves_is_taken_out_by_an_administrator() {
    let (mut world, group) = group_of(3);
    let queue = world.queue(0, &group);
    assert_eq!(world.clients[0].delete_chat(queue), Err(Error::LastAdmin));

    let (bruno, carla) = (world.me(1), world.me(2));
    world
        .change(0, &group, GroupChange::Admin(carla.clone(), true))
        .unwrap();
    world.run();
    let queue = world.queue(1, &group);
    world.clients[1].delete_chat(queue).unwrap();
    world.clients[1].queue_deleted(queue).unwrap();
    // Both administrators try at once, and one of them wins.
    world.run();
    for person in [0, 2] {
        assert_eq!(world.members(person, &group), ["Anna*", "Carla*"]);
        let notes = world.notes(person, &group);
        assert!(notes.last() == Some(&Note::Left));
        assert!(!notes.contains(&Note::Removed(bruno.clone())));
    }

    let queue = world.queue(0, &group);
    world.clients[0].delete_chat(queue).unwrap();
    world.run();
    assert_eq!(world.members(2, &group), ["Carla*"]);
    // Alone, there is nobody to choose.
    world.clients[2].send(&group, "hello?").unwrap();
    let queue = world.queue(2, &group);
    world.clients[2].delete_chat(queue).unwrap();
}

#[test]
fn a_name_changes_for_everyone() {
    let (mut world, group) = group_of(3);
    let queue = world.queue(1, &group);
    world.clients[1].introduce(queue, "Bruno R.").unwrap();
    world.run();
    for person in 0..3 {
        assert_eq!(
            world.members(person, &group),
            ["Anna*", "Bruno R.", "Carla"]
        );
    }
}

#[test]
fn contacts_are_recognised() {
    let (mut world, group) = group_of(3);
    let (bruno, chat) = (world.me(1), world.chat(0, 1));
    let chats = world.clients[0].chats().unwrap();
    let queue = chats
        .iter()
        .find(|c| c.conversation.as_ref() == Some(&chat))
        .unwrap()
        .queue;
    world.clients[0].rename(queue, "Il mio Bruno").unwrap();
    let known = |group: Group| {
        let mut people = group.people.into_iter();
        people.find(|p| p.identity == bruno).unwrap().known_as
    };
    assert_eq!(
        known(world.group(0, &group)).as_deref(),
        Some("Il mio Bruno")
    );
    // Carla has never spoken to them alone.
    assert_eq!(known(world.group(2, &group)), None);
    let (queue, chat) = (world.queue(0, &group), world.chat(0, 1));
    let again = world.clients[0].invite_to_group(queue, &chat);
    assert_eq!(again, Err(Error::AlreadyMember));
}

fn photo() -> About {
    About {
        kind: Kind::Photo,
        format: Format::Jpeg,
        width: 640,
        height: 480,
        duration: 0,
        preview: Vec::new(),
        caption: "Ciao".into(),
        name: String::new(),
    }
}

#[test]
fn a_photo_reaches_everyone_and_nobody_can_erase_it() {
    let (mut world, group) = group_of(3);
    world.clients[1]
        .send_file(&group, photo(), b"photo", Manner::default())
        .unwrap();
    let sending = world.clients[1].next_transfer(Direction::Up, &[]).unwrap();
    let sending = sending.unwrap();
    let Work::Send(part, _) = &sending.work else {
        panic!("nothing to send");
    };
    world.clients[1]
        .transferred(&sending, Outcome::Done)
        .unwrap();
    world.run();
    let writer = world.me(1);
    for reader in [0, 2] {
        let client = &mut world.clients[reader];
        let message = client.history(&group, 1).unwrap().pop().unwrap();
        assert!(message.sender.as_ref() == Some(&writer));
        let Content::Media(media) = message.content else {
            panic!("not a photo");
        };
        assert_eq!(media.about.caption, "Ciao");
        let fetching = client.next_transfer(Direction::Down, &[]).unwrap().unwrap();
        assert!(fetching.part == sending.part && fetching.work == Work::Fetch);
        client
            .transferred(&fetching, Outcome::Fetched(part.clone()))
            .unwrap();
        assert_eq!(client.file(message.number), Ok(b"photo".to_vec()));
        // Another member may still need it.
        assert!(
            client
                .next_transfer(Direction::Down, &[])
                .unwrap()
                .is_none()
        );
    }
}

#[test]
fn a_verified_contact_is_so_in_groups_too() {
    let (mut world, group) = group_of(3);
    let chat = world.chat(0, 1);
    world.clients[0].set_verified(&chat, true).unwrap();
    let mut verified = |person| {
        let people = world.group(person, &group).people.into_iter();
        let people = people.filter(|person| person.verified);
        people.map(|person| person.name).collect::<Vec<_>>()
    };
    assert_eq!(verified(0), ["Bruno"]);
    assert!(verified(1).is_empty());
}

#[test]
fn a_device_that_dies_after_filling_a_slot_does_not_block_the_group() {
    let (mut world, group) = group_of(3);
    let bruno = world.me(1);
    world
        .change(0, &group, GroupChange::Admin(bruno, true))
        .unwrap();
    world.run();
    world
        .change(0, &group, GroupChange::Rename("Mare".into()))
        .unwrap();
    let task = world.clients[0].slot_tasks().unwrap().remove(0);
    world.slots.insert(task.slot, task.offer.unwrap());
    // Anna is never seen again. Bruno finds her change in the slot.
    let anna = world.clients.remove(0);
    world.change(0, &group, GroupChange::Open(true)).unwrap();
    world.run();
    // Carla never received Anna's change, only what came after it.
    for person in 0..2 {
        let shown = world.group(person, &group);
        assert!(shown.name == "Mare" && shown.open);
    }
    world.clients[1].send(&group, "ci siamo").unwrap();
    world.run();
    assert_eq!(world.texts(0, &group), ["ci siamo"]);

    // She does come back, and understands that her change was made.
    world.clients.insert(0, anna);
    world.run();
    let shown = world.group(0, &group);
    assert!(shown.name == "Mare" && shown.open && !shown.changing);
    assert_eq!(world.texts(0, &group), ["ci siamo"]);
}

#[test]
fn false_messages_from_the_future_do_not_stay() {
    let (mut world, group) = group_of(2);
    // Hold back a change, so that the message after it comes early.
    world
        .change(0, &group, GroupChange::Rename("Mare".into()))
        .unwrap();
    world.use_slots(0);
    world.clients[0].send(&group, "early").unwrap();
    let mut envelopes = Vec::new();
    while let Some(envelope) = world.clients[0].next_to_send(&[]).unwrap() {
        world.clients[0].sent(envelope.id).unwrap();
        envelopes.push(envelope);
    }
    let queue = world.queue(1, &group);
    let early = envelopes.last().unwrap();
    let event = world.clients[1].receive(queue, early.id, &early.payload);
    assert!(event == Ok(Some(Event::Group(group.clone()))));
    assert!(world.texts(1, &group).is_empty());

    // An empty slot means that nobody can have written it.
    let task = world.clients[1].slot_tasks().unwrap().remove(0);
    assert!(task.offer.is_none());
    world.clients[1].slot_holds(&task, None).unwrap();
    assert!(world.clients[1].slot_tasks().unwrap().is_empty());

    // It comes again, and this time the slot explains it.
    let id = EnvelopeId::random().unwrap();
    world.clients[1].receive(queue, id, &early.payload).unwrap();
    world.run();
    assert_eq!(world.texts(1, &group), ["early"]);
    assert_eq!(world.group(1, &group).name, "Mare");
}

#[test]
fn nonsense_in_a_slot_does_not_block_the_group() {
    let (mut world, group) = group_of(3);
    let bruno = world.me(1);
    world
        .change(0, &group, GroupChange::Admin(bruno, true))
        .unwrap();
    world.run();
    world
        .change(0, &group, GroupChange::Rename("Mare".into()))
        .unwrap();
    // A member can know the slot, and fill it to spite the others.
    let task = world.clients[0].slot_tasks().unwrap().remove(0);
    world.slots.insert(task.slot, b"nonsense".to_vec());
    world.change(1, &group, GroupChange::Open(true)).unwrap();
    world.run();
    for person in 0..3 {
        let shown = world.group(person, &group);
        assert!(shown.name == "Mare" && shown.open && !shown.changing);
    }

    // Carla learns of a change without having looked for its slot, and must still find
    // the next one where the others do.
    let rename = GroupChange::Rename("Lago".into());
    world.change(0, &group, rename).unwrap();
    let task = world.clients[0].slot_tasks().unwrap().remove(0);
    world.slots.insert(task.slot, b"nonsense".to_vec());
    while world.use_slots(0) > 0 {}
    world.send_all(0);
    world.receive(2, usize::MAX);
    let queue = world.queue(2, &group);
    world.clients[2].introduce(queue, "Carlotta").unwrap();
    world.change(0, &group, GroupChange::Open(false)).unwrap();
    world.run();
    for person in 0..3 {
        let shown = world.group(person, &group);
        assert!(shown.name == "Lago" && !shown.open);
        assert_eq!(
            world.members(person, &group),
            ["Anna*", "Bruno*", "Carlotta"]
        );
    }
}

#[test]
fn nothing_waits_for_someone_who_is_gone() {
    let (mut world, group) = group_of(3);
    world.clients[1].send(&group, "ciao").unwrap();
    assert_eq!(world.clients[1].unsent(), Ok(2));
    let carla = world.me(2);
    let queue = world.queue(2, &group);
    world.change(0, &group, GroupChange::Remove(carla)).unwrap();
    while world.use_slots(0) > 0 {}
    let mut told = 0;
    while let Some(envelope) = world.clients[0].next_to_send(&[]).unwrap() {
        // If she has already deleted everything, there is no point in trying for ever.
        if envelope.to.queue() == queue {
            assert_eq!(world.clients[0].undeliverable(envelope.id), Ok(true));
            told += 1;
        } else {
            world.clients[0].sent(envelope.id).unwrap();
            let to = envelope.to.queue();
            world.queues.entry(to).or_default().push_back(envelope);
        }
    }
    assert_eq!(told, 1);
    world.receive(1, usize::MAX);
    assert_eq!(world.clients[1].unsent(), Ok(1), "only for Anna");
}

#[test]
fn a_message_waits_until_the_relay_has_it() {
    let (mut world, group) = group_of(3);
    world.clients[0].send(&group, "ciao").unwrap();
    let waiting = |world: &mut World| {
        let mut last = world.clients[0].history(&group, 1).unwrap();
        last.pop().unwrap().waiting
    };
    assert!(waiting(&mut world));
    // For at least one of the others: some may have lost their phone.
    let envelope = world.clients[0].next_to_send(&[]).unwrap().unwrap();
    world.clients[0].sent(envelope.id).unwrap();
    assert!(!waiting(&mut world));
    assert_eq!(world.clients[0].unsent(), Ok(1));
}

#[test]
fn members_renew_their_keys_when_they_write() {
    let (mut world, group) = group_of(3);
    let tasks =
        |world: &mut World, person: usize| world.clients[person].slot_tasks().unwrap().len();
    // Whoever has just joined has keys that others have handled.
    world.clients[1].send(&group, "ciao").unwrap();
    assert_eq!(tasks(&mut world, 1), 1);
    world.run();
    world.clients[1].send(&group, "ancora").unwrap();
    assert_eq!(tasks(&mut world, 1), 0);
    world.run();
    // Adding people renewed those of the first.
    world.clients[0].send(&group, "ciao").unwrap();
    assert_eq!(tasks(&mut world, 0), 0);
    world.run();
    assert_eq!(world.texts(2, &group), ["ciao", "ancora", "ciao"]);
}

/// How many different orders to try. Each takes a few seconds.
const SEEDS: u64 = 4;

/// Numbers that look random and are the same at every run.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % sides as u64) as usize
    }
}

#[test]
fn everyone_ends_up_with_the_same_group_whatever_the_order() {
    let run = |seed: u64| {
        let (mut world, group) = group_of(5);
        let mut dice = Dice((seed + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let all: Vec<_> = (0..5).map(|person| world.me(person)).collect();
        // Two who are always administrators, so that the group can always change.
        let second = GroupChange::Admin(all[1].clone(), true);
        world.change(0, &group, second).unwrap();
        world.run();
        let mut sent = vec![Vec::new(); 5];
        for step in 0..120 {
            let person = dice.roll(5);
            match dice.roll(10) {
                0..=2 => {
                    let text = format!("{step}");
                    if world.clients[person].send(&group, &text).is_ok() {
                        sent[person].push(text);
                    }
                }
                3..=5 => drop(world.receive(person, 1 + dice.roll(3))),
                6 => drop(world.use_slots(person)),
                7 => drop(world.send_all(person)),
                8 => {
                    let queue = world.queue(person, &group);
                    let name = format!("{} {step}", NAMES[person]);
                    world.clients[person].introduce(queue, &name).unwrap();
                }
                _ => {
                    let other = all[2 + dice.roll(3)].clone();
                    let change = match dice.roll(4) {
                        0 => GroupChange::Rename(format!("Gita {step}")),
                        1 => GroupChange::Open(dice.roll(2) == 0),
                        2 => GroupChange::Admin(other, dice.roll(2) == 0),
                        // Rarely, or nobody would be left.
                        _ if step > 100 => GroupChange::Remove(other),
                        _ => continue,
                    };
                    let result = world.change(person, &group, change);
                    assert!(matches!(
                        result,
                        Ok(()) | Err(Error::NotAllowed | Error::Closed)
                    ));
                }
            }
        }
        world.run();
        let (members, shown) = (world.members(0, &group), world.group(0, &group));
        for person in 1..5 {
            if world.closed(person, &group) {
                continue;
            }
            assert_eq!(world.members(person, &group), members, "seed {seed}");
            let theirs = world.group(person, &group);
            assert!(theirs.name == shown.name && theirs.open == shown.open);
            assert!(!theirs.changing);
            // Nobody misses a message from those who were never removed.
            let texts = world.texts(person, &group);
            for text in sent[0].iter().chain(&sent[1]) {
                assert!(texts.contains(text), "seed {seed}, {person} misses {text}");
            }
        }
    };
    std::thread::scope(|threads| {
        for seed in 0..SEEDS {
            threads.spawn(move || run(seed));
        }
    });
}

#[test]
fn members_enter_a_call_with_a_key_that_changes_with_the_group() {
    let (mut world, group) = group_of(4);
    let (room, outsider) = (RoomId::new().unwrap(), 3);
    let enter = |world: &mut World, person: usize| {
        let entered = world.clients[person].enter_group_call(&group, room);
        entered.map(|(at, cipher)| {
            assert_eq!(at, relay());
            cipher
        })
    };
    let ours = world.clients[0].start_group_call(&group, room).unwrap();
    world.run();
    let mut ciphers: Vec<_> = (0..4).map(|n| enter(&mut world, n).unwrap()).collect();
    for person in 1..4 {
        let calls = world.clients[person].open_group_calls(&group).unwrap();
        assert!(calls.len() == 1 && calls[0].room == room);
        assert_eq!(world.unread(person, &group), 1);
    }
    let hello = ciphers[0].seal(b"ciao", true).unwrap();
    let anna = world.me(0);
    for cipher in &mut ciphers[1..] {
        let opened = cipher.open(&hello).unwrap();
        assert!(opened.who == anna && opened.payload == b"ciao");
    }

    // The relay sends her what she said before her program started again.
    let mut again = enter(&mut world, 0).unwrap();
    assert_eq!(again.open(&hello), Err(Error::Rejected));

    let dario = world.me(outsider);
    world.change(0, &group, GroupChange::Remove(dario)).unwrap();
    world.run();
    for (client, cipher) in world.clients.iter_mut().zip(&mut ciphers).take(3) {
        let key = client.group_call_key(&group, room).unwrap();
        cipher.renew(key);
    }
    let secret = ciphers[0].seal(b"segreto", true).unwrap();
    assert!(ciphers[1].open(&secret).is_ok());
    assert_eq!(ciphers[outsider].open(&secret), Err(Error::Rejected));
    let client = &mut world.clients[outsider];
    assert_eq!(client.start_group_call(&group, room), Err(Error::Closed));
    let key = client.group_call_key(&group, room);
    assert_eq!(key.err(), Some(Error::Closed));
    assert_eq!(enter(&mut world, outsider).err(), Some(Error::Closed));

    // What remains of it.
    world.clients[0].left_group_call(ours, 60).unwrap();
    world.clients[0].left_group_call(ours, 5).unwrap();
    let theirs = world.clients[1].open_group_calls(&group).unwrap()[0].record;
    assert_eq!(world.clients[0].open_group_calls(&group).unwrap().len(), 1);
    for (person, record, talked) in [(0, ours, 65), (1, theirs, 0)] {
        world.clients[person].group_call_over(record).unwrap();
        assert!(
            world.clients[person]
                .open_group_calls(&group)
                .unwrap()
                .is_empty()
        );
        let history = world.clients[person].history(&group, 100).unwrap();
        let expected = PastGroupCall {
            room,
            over: true,
            talked,
        };
        let found = |message: &Message| message.content == Content::GroupCallRecord(expected);
        assert!(history.iter().any(found));
        assert_eq!(
            world.unread(person, &group),
            usize::from(person == 1) as u32
        );
    }
    let queue = world.queue(1, &group);
    world.clients[1].delete_chat(queue).unwrap();
    world.clients[1].group_call_over(theirs).unwrap();
}

#[test]
fn a_call_is_either_for_two_or_for_a_group() {
    let (mut world, group) = group_of(2);
    let chat = world.chat(0, 1);
    let room = RoomId::new().unwrap();
    let anna = &mut world.clients[0];
    assert_eq!(anna.start_group_call(&chat, room), Err(Error::NoCalls));
    assert_eq!(
        anna.enter_group_call(&chat, room).err(),
        Some(Error::NoCalls)
    );
    assert_eq!(anna.call_relay(&group), Err(Error::NoCalls));
    for _ in 0..6 {
        anna.start_group_call(&group, RoomId::new().unwrap())
            .unwrap();
    }
    assert_eq!(anna.open_group_calls(&group).unwrap().len(), 4);
}
