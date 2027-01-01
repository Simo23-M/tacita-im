//! Editing, forwarding and mentioning, keeping chats in their place, finding what was said,
//! and copying it all.

#[path = "common/world.rs"]
mod world;

use std::num::NonZeroU32;
use std::time::{Duration, SystemTime};

use tacita_core::Error;
use tacita_core::backup::BackupKey;
use tacita_core::client::backup::Restored;
use tacita_core::client::files::{FileState, Manner};
use tacita_core::client::place::Place;
use tacita_core::client::wallpaper::{MAX_WALLPAPER, Wallpaper};
use tacita_core::client::{Chat, Client, Event, Message};
use tacita_core::content::Content;
use tacita_core::device::ConversationId;
use tacita_core::media::{About, Format, Kind};
use tacita_core::poll::{Choices, Poll};
use world::{World, relay};

const ANN: usize = 0;
const BOB: usize = 1;
const CARL: usize = 2;
const PC: usize = 3;

fn document(caption: &str) -> About {
    About {
        kind: Kind::Document,
        format: Format::Unknown,
        width: 0,
        height: 0,
        duration: 0,
        preview: Vec::new(),
        caption: caption.into(),
        name: "Conto.pdf".into(),
    }
}

fn id(chat: &Chat) -> &ConversationId {
    chat.conversation.as_ref().unwrap()
}

/// Ann knows Bob and Carl, and all three are in a group.
fn friends() -> World {
    let mut world = World::new(3);
    world.connect(ANN, BOB);
    world.connect(ANN, CARL);
    world.clients[ANN]
        .create_group(&relay(), "Gita", "Ann")
        .unwrap();
    let group = world.group(ANN);
    for (person, name) in [(BOB, "Bob"), (CARL, "Carl")] {
        let contact = world.chat(ANN, person);
        world.clients[ANN]
            .invite_to_group(group.queue, id(&contact))
            .unwrap();
        world.run();
        world.clients[person].join_group(id(&group), name).unwrap();
        world.run();
    }
    world
}

fn last(world: &mut World, device: usize, chat: &Chat) -> Message {
    world.history(device, chat).pop().unwrap()
}

fn send_file(world: &mut World, from: usize, chat: &Chat, caption: &str, data: &[u8]) {
    world.clients[from]
        .send_file(id(chat), document(caption), data, Manner::default())
        .unwrap();
    world.run();
}

#[test]
fn a_message_is_edited_for_everyone_by_its_author() {
    let mut world = friends();
    let group = world.group(ANN);
    world.write(ANN, BOB, "alle 8");
    world.clients[ANN].send(id(&group), "chi viene?").unwrap();
    world.run();
    let (ann, bob) = (world.chat(ANN, BOB), world.chat(BOB, ANN));
    let of = |world: &mut World, device, chat| last(world, device, chat).number;
    let number = of(&mut world, ANN, &ann);
    for text in ["alle 9", "alle 10"] {
        world.clients[ANN].edit(id(&ann), number, text).unwrap();
    }
    // The same again says nothing.
    world.clients[ANN]
        .edit(id(&ann), number, "alle 10")
        .unwrap();
    world.run();
    assert_eq!(world.with(BOB, ANN), ["alle 10"]);
    assert_eq!(world.with(ANN, BOB), [">alle 10"]);
    assert!(last(&mut world, BOB, &bob).edited && last(&mut world, ANN, &ann).edited);
    let told = |(_, event): &(usize, Event)| matches!(event, Event::Message(..));
    assert!(!world.events.iter().any(told), "nobody is called for it");

    // Only the author can, and only with something to read.
    let theirs = of(&mut world, BOB, &bob);
    let refused = world.clients[BOB].edit(id(&bob), theirs, "mai");
    assert_eq!(refused, Err(Error::CannotAnswer));
    let in_group = of(&mut world, BOB, &group);
    let refused = world.clients[BOB].edit(id(&group), in_group, "mai");
    assert_eq!(refused, Err(Error::CannotAnswer));
    let refused = world.clients[ANN].edit(id(&ann), number, " ");
    assert_eq!(refused, Err(Error::CannotAnswer));
    let long = "x".repeat(1 << 20);
    let refused = world.clients[ANN].edit(id(&ann), number, &long);
    assert_eq!(refused, Err(Error::TooLong));

    let number = of(&mut world, ANN, &group);
    world.clients[ANN]
        .edit(id(&group), number, "chi viene domani?")
        .unwrap();
    world.run();
    for device in [BOB, CARL] {
        assert_eq!(world.texts(device, &group), ["chi viene domani?"]);
    }

    // What is deleted stays so.
    let number = of(&mut world, ANN, &ann);
    world.clients[ANN].delete_message(id(&ann), number).unwrap();
    let refused = world.clients[ANN].edit(id(&ann), number, "ancora");
    assert_eq!(refused, Err(Error::CannotAnswer));
}

#[test]
fn who_had_read_a_message_is_told_that_it_was_edited() {
    let mut world = World::new(4);
    world.connect(ANN, BOB);
    world.link(BOB, PC);
    for text in ["alle 8", "in piazza"] {
        world.write(ANN, BOB, text);
    }
    world.run();
    let ann = world.chat(ANN, BOB);
    let numbers = world.history(ANN, &ann);
    let numbers: Vec<_> = numbers.iter().rev().take(2).map(|it| it.number).collect();
    let edit = |world: &mut World, which: usize, text| {
        let client = &mut world.clients[ANN];
        client.edit(id(&ann), numbers[which], text).unwrap();
        world.run();
    };
    let revised = |world: &mut World, device| {
        let chat = world.chat(device, ANN);
        let texts = world.history(device, &chat);
        chat.revised.map(|it| {
            let last = texts.iter().find(|message| message.number == it.last);
            (it.count, last.unwrap().content.clone())
        })
    };
    let text = |text: &str| Content::Text(text.into());

    // Whoever has not read it yet will only read the new words.
    edit(&mut world, 0, "in centro");
    assert!(revised(&mut world, BOB).is_none());

    let queue = |world: &mut World, device| world.chat(device, ANN).queue;
    let bob = queue(&mut world, BOB);
    world.clients[BOB].mark_read(bob).unwrap();
    world.run();
    edit(&mut world, 1, "alle 9");
    for device in [BOB, PC] {
        assert!(revised(&mut world, device) == Some((1, text("alle 9"))));
        assert_eq!(world.chat(device, ANN).unread, 0);
    }
    edit(&mut world, 0, "al parco");
    edit(&mut world, 1, "alle 10");
    assert!(revised(&mut world, BOB) == Some((2, text("al parco"))));
    assert!(world.chat(ANN, BOB).revised.is_none(), "they are hers");

    // A device linked now receives them as they are, and has nothing to tell.
    world.link(BOB, CARL);
    assert!(revised(&mut world, CARL).is_none());

    // Seeing them on one device is enough, and what is deleted says it by itself.
    let pc = queue(&mut world, PC);
    world.clients[PC].mark_read(pc).unwrap();
    world.run();
    assert!(revised(&mut world, BOB).is_none() && revised(&mut world, PC).is_none());
    edit(&mut world, 0, "al lago");
    assert!(revised(&mut world, BOB).is_some());
    world.clients[ANN]
        .delete_message(id(&ann), numbers[0])
        .unwrap();
    world.run();
    assert!(revised(&mut world, BOB).is_none());
}

#[test]
fn what_is_written_with_a_file_can_be_edited_and_the_answer_stays() {
    let mut world = World::new(2);
    world.connect(ANN, BOB);
    let (ann, bob) = (world.chat(ANN, BOB), world.chat(BOB, ANN));
    send_file(&mut world, ANN, &ann, "Ecco", &[7; 9]);
    let number = last(&mut world, ANN, &ann).number;
    world.clients[ANN].edit(id(&ann), number, "").unwrap();
    world.run();
    let received = last(&mut world, BOB, &bob);
    assert_eq!(received.content.media().unwrap().about.caption, "");
    assert!(world.clients[BOB].file(received.number) == Ok(vec![7; 9]));

    world.clients[BOB]
        .reply(id(&bob), received.number, "grazie")
        .unwrap();
    let answer = last(&mut world, BOB, &bob).number;
    world.clients[BOB]
        .edit(id(&bob), answer, "grazie!")
        .unwrap();
    world.run();
    let answer = last(&mut world, ANN, &ann);
    assert!(answer.content.answers().is_some() && answer.edited);
    assert!(answer.content.body() == &Content::Text("grazie!".into()));
}

#[test]
fn two_devices_that_edit_together_agree() {
    let mut world = World::new(4);
    world.connect(ANN, BOB);
    world.link(ANN, PC);
    world.write(ANN, BOB, "uno");
    world.run();
    for (device, text) in [(ANN, "due"), (PC, "tre")] {
        let chat = world.chat(device, BOB);
        let number = last(&mut world, device, &chat).number;
        world.clients[device].edit(id(&chat), number, text).unwrap();
    }
    world.run();
    assert_eq!(world.with(ANN, BOB), [">tre"]);
    assert_eq!(world.with(PC, BOB), [">tre"]);
    assert_eq!(world.with(BOB, ANN), ["tre"]);

    // A later device knows which version it is, or it would refuse the next.
    world.link(ANN, CARL);
    let chat = world.chat(CARL, BOB);
    let message = last(&mut world, CARL, &chat);
    assert!(message.edited);
    world.clients[CARL]
        .edit(id(&chat), message.number, "a")
        .unwrap();
    world.run();
    for device in [ANN, PC, CARL] {
        assert_eq!(world.with(device, BOB), [">a"]);
    }
    assert_eq!(world.with(BOB, ANN), ["a"]);
}

#[test]
fn a_long_text_edited_many_times_reaches_a_new_device() {
    let mut world = World::new(3);
    world.connect(ANN, BOB);
    let long = "x".repeat(30_000);
    for number in 0..4 {
        world.write(ANN, BOB, "breve");
        let chat = world.chat(ANN, BOB);
        let message = last(&mut world, ANN, &chat).number;
        // Nothing can be done with it before it leaves.
        world.run();
        world.clients[ANN]
            .edit(id(&chat), message, &format!("{number}{long}"))
            .unwrap();
    }
    world.run();
    world.link(ANN, CARL);
    assert!(world.with(CARL, BOB) == world.with(ANN, BOB));
    let chat = world.chat(CARL, BOB);
    assert!(world.history(CARL, &chat).iter().all(|it| it.edited));
}

#[test]
fn what_is_forwarded_does_not_say_from_where() {
    let mut world = friends();
    let group = world.group(ANN);
    let (bob, carl) = (world.chat(ANN, BOB), world.chat(ANN, CARL));
    world.write(BOB, ANN, "domanda");
    world.run();
    let asked = last(&mut world, ANN, &bob).number;
    world.clients[ANN]
        .reply(id(&bob), asked, "risposta")
        .unwrap();
    world.run();
    let text = last(&mut world, ANN, &bob).number;
    let to = [carl.queue, group.queue];
    world.clients[ANN].forward(text, &to).unwrap();
    world.run();
    let with_ann = world.chat(CARL, ANN);
    for chat in [&with_ann, &group] {
        let received = last(&mut world, CARL, chat).content;
        assert!(received.body() == &Content::Text("risposta".into()));
        assert!(received.answers().is_none() && received.extras().unwrap().forwarded);
    }

    // A file leaves again, for whoever can open it now.
    send_file(&mut world, ANN, &bob, "Ecco", &[5; 9]);
    let number = last(&mut world, ANN, &bob).number;
    world.clients[ANN].forward(number, &to).unwrap();
    world.run();
    let with_ann = world.chat(CARL, ANN);
    for chat in [&with_ann, &group] {
        let received = last(&mut world, CARL, chat);
        assert!(received.content.extras().unwrap().forwarded);
        assert_eq!(received.content.media().unwrap().about.caption, "Ecco");
        assert!(world.clients[CARL].file(received.number) == Ok(vec![5; 9]));
    }
}

#[test]
fn not_everything_can_be_forwarded() {
    let mut world = friends();
    let (bob, carl) = (world.chat(ANN, BOB), world.chat(ANN, CARL));
    let once = Manner {
        once: Some(tacita_core::media::Viewing::from_seconds(3)),
        ..Manner::default()
    };
    let photo = About {
        kind: Kind::Photo,
        format: Format::Jpeg,
        width: 640,
        height: 480,
        name: String::new(),
        ..document("")
    };
    world.clients[ANN]
        .send_file(id(&bob), photo, &[1; 9], once)
        .unwrap();
    world.write(ANN, BOB, "sbagliato");
    world.run();
    let history = world.history(ANN, &bob);
    let [.., photo, text] = &history[..] else {
        panic!("two messages");
    };
    world.clients[ANN]
        .delete_message(id(&bob), text.number)
        .unwrap();
    for message in [photo, text] {
        let refused = world.clients[ANN].forward(message.number, &[carl.queue]);
        assert_eq!(refused, Err(Error::CannotAnswer));
    }

    // Nobody has joined yet: a text waits, a file cannot.
    send_file(&mut world, ANN, &bob, "", &[1; 9]);
    let file = last(&mut world, ANN, &bob).number;
    world.write(ANN, BOB, "ciao");
    let text = last(&mut world, ANN, &bob).number;
    world.clients[ANN].invite(&relay()).unwrap();
    let chats = world.clients[ANN].chats().unwrap();
    let empty = chats.iter().find(|chat| chat.conversation.is_none());
    let empty = empty.unwrap().queue;
    let refused = world.clients[ANN].forward(file, &[carl.queue, empty]);
    assert_eq!(refused, Err(Error::NotConnected));
    assert!(world.with(ANN, CARL).is_empty(), "to all, or to none");
    world.clients[ANN].forward(text, &[empty]).unwrap();
}

#[test]
fn who_is_mentioned_is_told_so() {
    let mut world = friends();
    let group = world.group(ANN);
    let (ann, bob, carl) = (world.person(ANN), world.person(BOB), world.person(CARL));
    let stranger = world.add();
    let stranger = world.person(stranger);
    let people = [bob.clone(), ann, bob.clone(), stranger];
    world.clients[ANN]
        .say(id(&group), "@Bob ci sei?", None, &people)
        .unwrap();
    world.run();
    let sent = last(&mut world, CARL, &group).content;
    assert!(sent.extras().unwrap().mentions == [bob]);
    assert!(world.group(BOB).mentioned);
    assert!(!world.group(CARL).mentioned && !world.group(ANN).mentioned);
    let queue = world.group(BOB).queue;
    world.clients[BOB].mark_read(queue).unwrap();
    assert!(!world.group(BOB).mentioned);

    // Between two people there is nobody else to call.
    let chat = world.chat(ANN, CARL);
    world.clients[ANN]
        .say(id(&chat), "@Carl", None, &[carl])
        .unwrap();
    assert!(last(&mut world, ANN, &chat).content == Content::Text("@Carl".into()));
}

#[test]
fn a_chat_stays_where_it_was_put_on_every_device() {
    let mut world = World::new(4);
    world.connect(ANN, BOB);
    world.connect(ANN, CARL);
    let (bob, carl) = (world.chat(ANN, BOB).queue, world.chat(ANN, CARL).queue);
    world.clients[ANN].set_place(bob, Place::Pinned).unwrap();
    world.clients[ANN].set_place(carl, Place::Archived).unwrap();
    let later = SystemTime::now() + Duration::from_secs(3600);
    world.clients[ANN].mute(carl, Some(later)).unwrap();
    world.link(ANN, PC);
    let place = |world: &mut World, device, person| world.chat(device, person).place;
    assert_eq!(place(&mut world, PC, BOB), Place::Pinned);
    assert_eq!(place(&mut world, PC, CARL), Place::Archived);
    assert!(world.chat(PC, CARL).muted.is_some());

    // It is muted: only this person brings it back.
    world.write(CARL, ANN, "ciao");
    world.run();
    assert_eq!(place(&mut world, ANN, CARL), Place::Archived);
    world.write(PC, CARL, "ciao a te");
    world.run();
    for device in [ANN, PC] {
        assert_eq!(place(&mut world, device, CARL), Place::Listed);
    }

    let on_pc = world.chat(PC, BOB).queue;
    world.clients[PC].set_place(on_pc, Place::Archived).unwrap();
    world.run();
    assert_eq!(place(&mut world, ANN, BOB), Place::Archived);
    world.write(BOB, ANN, "ci sei?");
    world.run();
    for device in [ANN, PC] {
        assert_eq!(place(&mut world, device, BOB), Place::Listed);
    }
}

#[test]
fn what_was_said_is_found() {
    let mut world = friends();
    let group = world.group(ANN);
    let (bob, carl) = (world.chat(ANN, BOB), world.chat(ANN, CARL));
    world.write(ANN, BOB, "Il treno è alle 8, perché no?");
    world.write(BOB, ANN, "TRENO perso");
    world.run();
    world.clients[ANN].send(id(&group), "niente treni").unwrap();
    send_file(&mut world, ANN, &carl, "la cena", &[1; 9]);
    let mut find = |text: &str, only: Option<&Chat>, limit| {
        let found = world.clients[ANN].search(text, only.map(id), limit);
        found
            .unwrap()
            .into_iter()
            .map(|found| (found.queue, found.message.outgoing))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        find("treno", None, 9),
        [(bob.queue, false), (bob.queue, true)]
    );
    assert_eq!(find("tren", None, 9).len(), 3);
    assert_eq!(find("tren", None, 1), [(group.queue, true)]);
    assert_eq!(find("tren", Some(&group), 9), [(group.queue, true)]);
    assert_eq!(find("PERCHE treno", None, 9), [(bob.queue, true)]);
    for text in ["conto.pdf", "cena"] {
        assert_eq!(find(text, None, 9), [(carl.queue, true)]);
    }
    for text in ["", "  ", "aereo", "%"] {
        assert!(find(text, None, 9).is_empty());
    }

    let number = last(&mut world, ANN, &group).number;
    world.clients[ANN]
        .delete_message(id(&group), number)
        .unwrap();
    let found = world.clients[ANN].search("treni", None, 9).unwrap();
    assert!(found.is_empty());
}

fn copy(client: &mut Client, with_files: bool) -> (Vec<u8>, BackupKey) {
    let mut file = Vec::new();
    let key = client.back_up(&mut file, with_files).unwrap();
    (file, key)
}

fn restored(chats: u32, present: u32) -> Result<Restored, Error> {
    Ok(Restored { chats, present })
}

#[test]
fn the_chats_come_back_from_a_copy_to_be_read() {
    let mut world = friends();
    let group = world.group(ANN);
    let bob = world.chat(ANN, BOB);
    world.clients[ANN].rename(bob.queue, "Roberto").unwrap();
    world.write(BOB, ANN, "ciao");
    world.run();
    let greeting = last(&mut world, ANN, &bob).number;
    world.clients[ANN].react(id(&bob), greeting, "👋").unwrap();
    world.clients[ANN].send(id(&bob), "sera").unwrap();
    world.run();
    let mine = last(&mut world, ANN, &bob).number;
    world.clients[ANN]
        .edit(id(&bob), mine, "buonasera")
        .unwrap();
    // More than one part.
    let data: Vec<u8> = (0..700_000_u32).map(|it| it as u8).collect();
    send_file(&mut world, ANN, &bob, "Ecco", &data);
    world.clients[CARL].send(id(&group), "io ci sono").unwrap();
    world.run();
    let minute = NonZeroU32::new(60);
    world.clients[ANN].set_lasting(bob.queue, minute).unwrap();
    world.clients[ANN].send(id(&bob), "tra noi").unwrap();
    world.run();

    let (file, key) = copy(&mut world.clients[ANN], true);
    let key: BackupKey = key.to_string().parse().unwrap();
    let new = world.add();
    let client = &mut world.clients[new];
    let wrong = client.restore(&file[..file.len() - 1], &key);
    assert!(wrong == Err(Error::DamagedBackup) && client.chats().unwrap().is_empty());
    assert_eq!(client.restore(&file[..], &key), restored(3, 0));
    assert_eq!(client.restore(&file[..], &key), restored(0, 3));
    assert!(client.mailboxes().unwrap().is_empty(), "nothing to ask for");
    assert!(client.relays().unwrap().is_empty(), "nor anyone to ask");
    client.set_profile_name("Ann").unwrap();

    let chats = world.clients[new].chats().unwrap();
    assert!(chats.iter().all(|chat| chat.restored && chat.closed));
    let bob = chats.iter().find(|chat| chat.name == "Roberto").unwrap();
    let texts = world.texts(new, bob);
    assert_eq!(texts, ["ciao", ">buonasera"]);
    let history = world.history(new, bob);
    let hello = |it: &&Message| it.content.body() == &Content::Text("ciao".into());
    let hello = history.iter().find(hello).unwrap();
    assert!(hello.reactions[0].ours && hello.reactions[0].emoji == "👋");
    let with_file = history.iter().find(|it| it.file.is_some()).unwrap();
    assert!(with_file.file == Some(FileState::Here));
    assert!(world.clients[new].file(with_file.number).unwrap() == data);
    let said = world.clients[new].search("buona", None, 9).unwrap();
    assert!(said.len() == 1 && said[0].message.edited);

    let trip = chats.iter().find(|chat| chat.group.is_some()).unwrap();
    assert_eq!(trip.group.as_deref(), Some("Gita"));
    assert_eq!(world.texts(new, trip), ["io ci sono"]);
    let carl = world.person(CARL);
    let people = world.clients[new].group(trip.queue).unwrap().people;
    let carl = people.iter().find(|it| it.identity == carl).unwrap();
    assert!(carl.name == "Carl" && !carl.member);

    // Nothing more can be done in them, except deleting them.
    let client = &mut world.clients[new];
    for chat in [bob, trip] {
        assert_eq!(client.write(chat.queue, "ehi"), Err(Error::Closed));
        client.delete_chat(chat.queue).unwrap();
    }
    assert!(client.queues_to_delete().unwrap().is_empty());
    assert_eq!(client.chats().unwrap().len(), 1);
    // A copy of a copy is as good.
    let (file, key) = copy(client, true);
    assert_eq!(client.restore(&file[..], &key), restored(0, 1));
}

#[test]
fn a_copy_without_files_says_that_they_are_not_there() {
    let mut world = World::new(3);
    world.connect(ANN, BOB);
    let bob = world.chat(ANN, BOB);
    send_file(&mut world, ANN, &bob, "Ecco", &[9; 200_000]);
    let (file, key) = copy(&mut world.clients[ANN], false);
    assert!(file.len() < 100_000);
    assert_eq!(world.clients[ANN].restore(&file[..], &key), restored(0, 1));

    // It can still become the device of someone, who gives it the other chats.
    let pc = world.add();
    assert_eq!(world.clients[pc].restore(&file[..], &key), restored(1, 0));
    world.link(ANN, pc);
    assert_eq!(world.clients[pc].chats().unwrap().len(), 2);

    // Beside a chat with the same person, which goes on as before.
    world.connect(CARL, BOB);
    world.write(CARL, BOB, "nuova");
    assert_eq!(world.clients[CARL].restore(&file[..], &key), restored(1, 0));
    world.run();
    let chats = world.clients[CARL].chats().unwrap();
    let old = chats.iter().find(|chat| chat.restored).unwrap();
    let message = last(&mut world, CARL, old);
    assert!(message.file == Some(FileState::Gone));
    let absent = world.clients[CARL].file(message.number);
    assert_eq!(absent, Err(Error::NoFile));
    let refused = world.clients[CARL].fetch_file(message.number);
    assert_eq!(refused, Err(Error::NoFile));
    world.write(BOB, CARL, "ti leggo");
    world.run();
    assert_eq!(world.with(BOB, CARL), ["nuova", ">ti leggo"]);
}

fn poll(multiple: bool) -> Poll {
    let options = ["Mare", "Montagna", "Città"].map(str::to_owned);
    Poll::new("Dove andiamo?", &options, multiple).unwrap()
}

/// Some of what happens is written in the chat after it.
fn last_poll(world: &mut World, device: usize, chat: &Chat) -> Message {
    let history = world.history(device, chat).into_iter();
    let mut polls = history.filter(|it| matches!(it.content.body(), Content::Poll(_)));
    polls.next_back().unwrap()
}

/// What each has chosen in the last poll of a chat, in order: `>` before one's own.
fn tally(world: &mut World, device: usize, chat: &Chat) -> Vec<String> {
    let message = last_poll(world, device, chat);
    let Content::Poll(poll) = message.content.body() else {
        panic!("not a poll");
    };
    let mut votes: Vec<_> = message
        .votes
        .iter()
        .map(|vote| {
            let chosen = (0..poll.options().len()).filter(|place| vote.choices.has(*place));
            let chosen: Vec<_> = chosen.map(|place| poll.options()[place].as_str()).collect();
            format!("{}{}", if vote.ours { ">" } else { "" }, chosen.join("+"))
        })
        .collect();
    votes.sort();
    votes
}

fn vote(world: &mut World, device: usize, chat: &Chat, places: &[usize]) -> Result<(), Error> {
    let number = last_poll(world, device, chat).number;
    world.clients[device].vote(id(chat), number, Choices::new(places)?)
}

#[test]
fn a_group_votes_and_everyone_counts_the_same() {
    let mut world = friends();
    let group = world.group(ANN);
    world.clients[ANN]
        .ask(id(&group), poll(false), None)
        .unwrap();
    world.run();
    for (device, place) in [(ANN, 0), (BOB, 1), (CARL, 1)] {
        vote(&mut world, device, &group, &[place]).unwrap();
    }
    world.run();
    assert_eq!(
        tally(&mut world, ANN, &group),
        [">Mare", "Montagna", "Montagna"]
    );
    // Bob changes his mind, and Carl takes it back.
    vote(&mut world, BOB, &group, &[2]).unwrap();
    vote(&mut world, CARL, &group, &[]).unwrap();
    world.run();
    assert_eq!(tally(&mut world, ANN, &group), ["", ">Mare", "Città"]);
    assert_eq!(tally(&mut world, CARL, &group), [">", "Città", "Mare"]);
    let voters = last(&mut world, CARL, &group).votes;
    assert_eq!(voters.iter().filter(|it| it.sender.is_some()).count(), 2);

    for wrong in [&[0, 1][..], &[3]] {
        let refused = vote(&mut world, ANN, &group, wrong);
        assert_eq!(refused, Err(Error::CannotAnswer));
    }
    // The question stays the one that they have answered.
    let number = last(&mut world, ANN, &group).number;
    let refused = world.clients[ANN].edit(id(&group), number, "Quando?");
    assert_eq!(refused, Err(Error::CannotAnswer));
    let bob = world.chat(ANN, BOB).queue;
    assert!(world.clients[ANN].forward(number, &[bob]).is_err());
    assert_eq!(
        world.clients[CARL].search("citta", None, 9).unwrap().len(),
        1
    );

    world.clients[ANN]
        .delete_message(id(&group), number)
        .unwrap();
    world.run();
    let left = last(&mut world, BOB, &group);
    assert!(left.content == Content::Deleted && left.votes.is_empty());
    let late = world.clients[BOB].vote(id(&group), left.number, Choices::new(&[0]).unwrap());
    assert_eq!(late, Err(Error::CannotAnswer));
}

#[test]
fn votes_follow_a_person_on_every_device_and_in_a_copy() {
    let mut world = World::new(3);
    world.connect(ANN, BOB);
    let (ann, bob) = (world.chat(ANN, BOB), world.chat(BOB, ANN));
    world.write(BOB, ANN, "che si fa?");
    world.run();
    let asked = last(&mut world, ANN, &ann).number;
    world.clients[ANN]
        .ask(id(&ann), poll(true), Some(asked))
        .unwrap();
    world.run();
    assert!(last(&mut world, BOB, &bob).content.answers().is_some());
    vote(&mut world, ANN, &ann, &[0, 2]).unwrap();
    vote(&mut world, BOB, &bob, &[1]).unwrap();
    world.run();
    let all = [">Mare+Città", "Montagna"];
    assert_eq!(tally(&mut world, ANN, &ann), all);

    // A new device knows them, and those that it gives come after.
    let pc = CARL;
    world.link(ANN, pc);
    // With it the chat goes on in a group of devices.
    let (ann, bob) = (world.chat(ANN, BOB), world.chat(BOB, ANN));
    let there = world.chat(pc, BOB);
    assert_eq!(tally(&mut world, pc, &there), all);
    vote(&mut world, pc, &there, &[2]).unwrap();
    world.run();
    for (device, chat) in [(ANN, &ann), (pc, &there)] {
        assert_eq!(tally(&mut world, device, chat), [">Città", "Montagna"]);
    }
    assert_eq!(tally(&mut world, BOB, &bob), [">Montagna", "Città"]);

    // Both at once: they agree on one.
    vote(&mut world, pc, &there, &[0]).unwrap();
    vote(&mut world, ANN, &ann, &[1]).unwrap();
    world.run();
    let agreed = tally(&mut world, ANN, &ann);
    assert_eq!(tally(&mut world, pc, &there), agreed);

    let (file, key) = copy(&mut world.clients[ANN], false);
    let mut reader = World::new(1);
    let found = reader.clients[ANN].restore(&file[..], &key);
    assert_eq!(found, restored(1, 0));
    let chat = reader.clients[ANN].chats().unwrap().remove(0);
    assert_eq!(tally(&mut reader, ANN, &chat), agreed);
    let refused = vote(&mut reader, ANN, &chat, &[2]);
    assert_eq!(refused, Err(Error::Closed));
    assert_eq!(tally(&mut reader, ANN, &chat), agreed);
    let queue = chat.queue;
    reader.clients[ANN].delete_chat(queue).unwrap();
}

#[test]
fn each_chat_has_its_own_wallpaper_which_goes_away_with_it() {
    let mut world = World::new(4);
    world.connect(ANN, BOB);
    world.connect(ANN, CARL);
    let (bob, carl) = (world.chat(ANN, BOB).queue, world.chat(ANN, CARL).queue);
    let shown = |world: &mut World| {
        let chats = world.clients[ANN].chats().unwrap();
        [bob, carl].map(|queue| {
            let chat = chats.iter().find(|chat| chat.queue == queue);
            chat.and_then(|chat| chat.wallpaper.clone())
        })
    };
    assert_eq!(shown(&mut world), [None, None]);

    let ann = &mut world.clients[ANN];
    ann.set_wallpaper(bob, Some("sea")).unwrap();
    ann.set_wallpaper_photo(carl, b"photo").unwrap();
    assert_eq!(ann.wallpaper_photo(bob).unwrap(), None);
    assert_eq!(ann.wallpaper_photo(carl).unwrap().unwrap(), b"photo");
    let [design, photo] = shown(&mut world);
    assert_eq!(design, Some(Wallpaper::Design("sea".into())));
    assert!(matches!(photo, Some(Wallpaper::Photo(_))));

    // Another photo is told from the first, and one takes the place of the other.
    let ann = &mut world.clients[ANN];
    ann.set_wallpaper_photo(carl, b"another").unwrap();
    ann.set_wallpaper_photo(bob, b"photo").unwrap();
    let [same, other] = shown(&mut world);
    assert!(same == photo && other != photo && other.is_some());
    let ann = &mut world.clients[ANN];
    ann.set_wallpaper(carl, Some("sea")).unwrap();
    assert_eq!(ann.wallpaper_photo(carl).unwrap(), None);
    ann.set_wallpaper(carl, None).unwrap();
    assert_eq!(shown(&mut world), [photo.clone(), None]);

    let ann = &mut world.clients[ANN];
    let heavy = vec![0; MAX_WALLPAPER + 1];
    assert_eq!(ann.set_wallpaper_photo(bob, &heavy), Err(Error::TooLong));
    let long = "a".repeat(100);
    assert_eq!(ann.set_wallpaper(bob, Some(&long)), Err(Error::TooLong));

    // It stays on this device, also when the person has another one.
    world.link(ANN, PC);
    assert_eq!(shown(&mut world)[0], photo);
    assert_eq!(world.chat(PC, BOB).wallpaper, None);

    let ann = &mut world.clients[ANN];
    ann.delete_chat(bob).unwrap();
    assert_eq!(ann.wallpaper_photo(bob).unwrap(), None);
    let gone = Err(Error::UnknownConversation);
    assert_eq!(ann.set_wallpaper(bob, Some("sea")), gone);
}
