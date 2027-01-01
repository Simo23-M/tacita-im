//! Messages that disappear.

#[path = "common/world.rs"]
mod world;

use std::num::NonZeroU32;
use std::thread::sleep;
use std::time::Duration;

use tacita_core::Error;
use tacita_core::address::QueueId;
use tacita_core::client::files::Manner;
use tacita_core::client::{Chat, Event};
use tacita_core::content::{Content, Note};
use tacita_core::media::{About, Format, Kind};
use world::{World, relay};

const ANN: usize = 0;
const BOB: usize = 1;
const CARL: usize = 2;

fn set(world: &mut World, device: usize, queue: QueueId, seconds: u32) -> Result<(), Error> {
    let result = world.clients[device].set_lasting(queue, NonZeroU32::new(seconds));
    world.run();
    result
}

fn lasting(chat: &Chat) -> u32 {
    chat.lasting.map_or(0, NonZeroU32::get)
}

/// Until what lasts a second is over.
fn pass() {
    sleep(Duration::from_millis(2100));
}

fn note(world: &mut World, device: usize, chat: &Chat) -> u32 {
    let last = world.history(device, chat).pop().unwrap();
    match last.content {
        Content::Note(Note::Lasting(seconds)) => seconds,
        _ => panic!("another message"),
    }
}

#[test]
fn what_is_written_disappears_from_both() {
    let mut world = World::new(2);
    world.connect(ANN, BOB);
    world.write(ANN, BOB, "resta");
    world.run();
    let ann = world.chat(ANN, BOB);
    set(&mut world, ANN, ann.queue, 1).unwrap();
    // It applies to both, and both are told.
    let (ann, bob) = (world.chat(ANN, BOB), world.chat(BOB, ANN));
    assert_eq!((lasting(&ann), lasting(&bob)), (1, 1));
    for (device, chat) in [(ANN, &ann), (BOB, &bob)] {
        assert_eq!(note(&mut world, device, chat), 1);
    }

    world.write(ANN, BOB, "passa");
    world.run();
    let number = world.history(BOB, &bob).pop().unwrap().number;
    let id = bob.conversation.clone().unwrap();
    world.clients[BOB].react(&id, number, "👍").unwrap();
    world.clients[BOB].reply(&id, number, "anche").unwrap();
    world.run();
    assert_eq!(world.texts(ANN, &ann), [">resta", ">passa", "anche"]);

    pass();
    // Ann has not read the answer, and Bob nothing: it does not disappear before.
    let expired = world.clients[ANN].expire().unwrap();
    assert!(expired.chats == [id.clone()] && expired.next.is_none());
    assert_eq!(world.texts(ANN, &ann), [">resta", "anche"]);
    world.clients[BOB].expire().unwrap();
    assert_eq!(world.texts(BOB, &bob), ["resta", "passa"]);
    assert_eq!(world.chat(BOB, ANN).unread, 2);
    for (device, chat) in [(ANN, &ann), (BOB, &bob)] {
        world.clients[device].mark_read(chat.queue).unwrap();
        // Reading again does not make them last longer.
        let next = world.clients[device].expire().unwrap().next;
        world.clients[device].mark_read(chat.queue).unwrap();
        assert_eq!(world.clients[device].expire().unwrap().next, next);
        assert!(next.is_some());
    }
    pass();
    for device in [ANN, BOB] {
        world.clients[device].expire().unwrap();
        assert!(world.clients[device].expire().unwrap().chats.is_empty());
    }
    assert_eq!(world.texts(ANN, &ann), [">resta"]);
    assert_eq!(world.texts(BOB, &bob), ["resta"]);

    // Bob can go back to messages that stay.
    set(&mut world, BOB, bob.queue, 0).unwrap();
    assert_eq!(lasting(&world.chat(ANN, BOB)), 0);
    assert_eq!(note(&mut world, ANN, &ann), 0);
    let before = world.history(ANN, &ann).len();
    set(&mut world, BOB, bob.queue, 0).unwrap();
    assert_eq!(world.history(ANN, &ann).len(), before, "nothing changed");
    world.write(ANN, BOB, "ciao");
    assert!(world.history(ANN, &ann).pop().unwrap().content == Content::Text("ciao".into()));
}

#[test]
fn a_file_first_leaves_and_then_disappears() {
    let mut world = World::new(2);
    world.connect(ANN, BOB);
    let ann = world.chat(ANN, BOB);
    let id = ann.conversation.clone().unwrap();
    set(&mut world, ANN, ann.queue, 1).unwrap();
    let about = About {
        kind: Kind::Document,
        format: Format::Unknown,
        width: 0,
        height: 0,
        duration: 0,
        preview: Vec::new(),
        caption: String::new(),
        name: "a.pdf".into(),
    };
    world.clients[ANN]
        .send_file(&id, about, &[1; 9], Manner::default())
        .unwrap();
    pass();
    let expired = world.clients[ANN].expire().unwrap();
    assert!(expired.chats.is_empty() && expired.next.is_none());
    world.run();
    assert!(world.clients[ANN].expire().unwrap().chats == [id]);

    let bob = world.chat(BOB, ANN);
    let theirs = world.history(BOB, &bob).pop().unwrap();
    assert!(world.clients[BOB].file(theirs.number) == Ok(vec![1; 9]));
    world.clients[BOB].mark_read(bob.queue).unwrap();
    pass();
    world.clients[BOB].expire().unwrap();
    let gone = world.clients[BOB].file(theirs.number);
    assert!(gone == Err(Error::NoFile));
}

#[test]
fn in_a_group_its_administrators_decide_also_for_who_comes_later() {
    let mut world = World::new(3);
    world.connect(ANN, BOB);
    world.connect(ANN, CARL);
    let queue = world.clients[ANN]
        .create_group(&relay(), "Gita", "Ann")
        .unwrap();
    let group = world.group(ANN);
    let id = group.conversation.clone().unwrap();
    let enter = |world: &mut World, person| {
        let contact = world.chat(ANN, person).conversation.unwrap();
        world.clients[ANN].invite_to_group(queue, &contact).unwrap();
        world.run();
        world.clients[person].join_group(&id, "").unwrap();
        world.run();
    };
    enter(&mut world, BOB);
    let bob = world.group(BOB);
    assert_eq!(set(&mut world, BOB, bob.queue, 60), Err(Error::NotAllowed));
    set(&mut world, ANN, queue, 60).unwrap();
    assert_eq!(note(&mut world, BOB, &bob), 60);
    enter(&mut world, CARL);
    for device in [ANN, BOB, CARL] {
        assert_eq!(lasting(&world.group(device)), 60);
    }
    let carl = world.group(CARL);
    world.clients[CARL].write(carl.queue, "ciao").unwrap();
    world.run();
    let received = world.history(BOB, &bob).pop().unwrap();
    assert!(received.content.body() == &Content::Text("ciao".into()));
    let seconds = received.content.extras().unwrap().lasting;
    assert_eq!(seconds, NonZeroU32::new(60));
    set(&mut world, ANN, queue, 0).unwrap();
    assert_eq!(lasting(&world.group(CARL)), 0);
    assert_eq!(set(&mut world, ANN, queue, u32::MAX), Err(Error::TooLong));
}

#[test]
fn the_other_devices_of_a_person_do_the_same() {
    let (ann, bob, pc, later) = (0, 1, 2, 3);
    let mut world = World::new(4);
    world.connect(ann, bob);
    world.link(ann, pc);
    let chat = world.chat(ann, bob);
    // A queue means something only on its own device.
    set(&mut world, pc, chat.queue, 0).unwrap_err();
    let on_pc = world.chat(pc, bob);
    set(&mut world, pc, on_pc.queue, 1).unwrap();
    for (device, other) in [(ann, bob), (bob, ann), (pc, bob)] {
        assert_eq!(lasting(&world.chat(device, other)), 1);
    }
    world.write(bob, ann, "ciao");
    world.run();
    // Read on one, it disappears from both.
    world.clients[ann].mark_read(chat.queue).unwrap();
    world.run();
    let seen = |(who, event): &(usize, Event)| *who == pc && matches!(event, Event::Seen(_));
    assert!(world.events.iter().any(seen));
    pass();
    for device in [ann, pc] {
        assert_eq!(world.clients[device].expire().unwrap().chats.len(), 1);
        assert!(world.with(device, bob).is_empty());
    }
    // A device that comes later knows how long they last, and does not bring any back.
    world.write(ann, bob, "ancora");
    pass();
    world.link(ann, later);
    world.clients[later].expire().unwrap();
    assert!(world.with(later, bob).is_empty());
    assert_eq!(lasting(&world.chat(later, bob)), 1);
}
