//! What is done with messages that are already in a chat.

#[path = "common/world.rs"]
mod world;

use std::time::{Duration, SystemTime};

use tacita_core::Error;
use tacita_core::client::files::{Direction, FileState, Manner, Work};
use tacita_core::client::{Chat, Client, Event, Message};
use tacita_core::content::Content;
use tacita_core::device::ConversationId;
use tacita_core::media::{About, Format, Kind};
use world::{World, relay};

const ANN: usize = 0;
const BOB: usize = 1;
const CARL: usize = 2;

fn document(name: &str) -> About {
    About {
        kind: Kind::Document,
        format: Format::Unknown,
        width: 0,
        height: 0,
        duration: 0,
        preview: Vec::new(),
        caption: "Ecco".into(),
        name: name.into(),
    }
}

fn id(chat: &Chat) -> &ConversationId {
    chat.conversation.as_ref().unwrap()
}

/// Ann and Bob in a chat, as each of them has it.
fn two() -> (World, Chat, Chat) {
    let mut world = World::new(2);
    world.connect(ANN, BOB);
    let (ann, bob) = (world.chat(ANN, BOB), world.chat(BOB, ANN));
    (world, ann, bob)
}

/// The three in a group that Ann has made.
fn three() -> (World, Chat) {
    let mut world = World::new(3);
    world.connect(ANN, BOB);
    world.connect(ANN, CARL);
    world.clients[ANN]
        .create_group(&relay(), "Gita", "Ann")
        .unwrap();
    let group = world.group(ANN);
    for person in [BOB, CARL] {
        let contact = world.chat(ANN, person);
        world.clients[ANN]
            .invite_to_group(group.queue, id(&contact))
            .unwrap();
        world.run();
        world.clients[person].join_group(id(&group), "").unwrap();
        world.run();
    }
    (world, group)
}

fn last(client: &mut Client, chat: &Chat) -> Message {
    client.history(id(chat), 1).unwrap().pop().unwrap()
}

/// `+` for those of this person.
fn reactions(message: &Message) -> Vec<String> {
    let mark = |ours| if ours { "+" } else { "" };
    let reactions = message.reactions.iter();
    reactions
        .map(|it| format!("{}{}", mark(it.ours), it.emoji))
        .collect()
}

#[test]
fn a_message_is_deleted_for_both() {
    let (mut world, ann, bob) = two();
    world.write(ANN, BOB, "ops");
    world.run();
    let theirs = last(&mut world.clients[BOB], &bob);
    world.clients[BOB]
        .react(id(&bob), theirs.number, "👍")
        .unwrap();
    world.run();

    // It is not Bob's.
    let refused = world.clients[BOB].delete_message(id(&bob), theirs.number);
    assert_eq!(refused, Err(Error::CannotAnswer));
    let ours = last(&mut world.clients[ANN], &ann);
    world.clients[ANN]
        .delete_message(id(&ann), ours.number)
        .unwrap();
    world.run();
    for (device, chat) in [(ANN, &ann), (BOB, &bob)] {
        let left = last(&mut world.clients[device], chat);
        assert!(left.content == Content::Deleted);
        assert!(left.reactions.is_empty());
        assert_eq!(left.outgoing, device == ANN);
    }
    let changed = |(who, event): &(usize, Event)| *who == BOB && matches!(event, Event::Changed(_));
    assert!(world.events.iter().any(changed));

    // Nothing more can be done with it, except taking away what remains.
    let left = last(&mut world.clients[BOB], &bob).number;
    let answer = world.clients[BOB].react(id(&bob), left, "👍");
    assert!(answer.is_ok(), "it may have been deleted a moment ago");
    assert!(last(&mut world.clients[BOB], &bob).reactions.is_empty());
    world.clients[BOB].forget_message(id(&bob), left).unwrap();
    assert!(world.history(BOB, &bob).is_empty());
    world.run();
    assert_eq!(world.history(ANN, &ann).len(), 1);
}

#[test]
fn a_message_that_has_not_left_never_leaves() {
    let (mut world, ann, bob) = two();
    world.off.insert(ANN);
    world.write(ANN, BOB, "ops");
    let number = last(&mut world.clients[ANN], &ann).number;
    world.clients[ANN].delete_message(id(&ann), number).unwrap();
    // What remains says to delete it.
    assert_eq!(world.clients[ANN].unsent(), Ok(1));
    world.off.clear();
    world.run();
    assert!(world.history(BOB, &bob).is_empty());

    // The same for a file that is still leaving, of which nobody knows.
    world.clients[ANN]
        .send_file(id(&ann), document("a.pdf"), &[1; 9], Manner::default())
        .unwrap();
    let number = last(&mut world.clients[ANN], &ann).number;
    world.clients[ANN].delete_message(id(&ann), number).unwrap();
    world.run();
    assert!(world.history(BOB, &bob).is_empty());
    assert!(last(&mut world.clients[ANN], &ann).content == Content::Deleted);
}

#[test]
fn a_message_deleted_for_oneself_stays_for_the_others() {
    let (mut world, ann, bob) = two();
    for text in ["uno", "due"] {
        world.write(ANN, BOB, text);
    }
    world.run();
    world.clients[BOB].mark_read(bob.queue).unwrap();
    let number = last(&mut world.clients[BOB], &bob).number;
    world.clients[BOB].forget_message(id(&bob), number).unwrap();
    world.run();
    assert_eq!(world.texts(BOB, &bob), ["uno"]);
    assert_eq!(world.texts(ANN, &ann), [">uno", ">due"]);

    // The next one does not take its number, or it would seem read already.
    world.write(ANN, BOB, "tre");
    world.run();
    assert_eq!(world.chat(BOB, ANN).unread, 1);
    assert!(last(&mut world.clients[BOB], &bob).number > number);

    // It leaves even if this device no longer shows it.
    world.off.insert(BOB);
    world.write(ANN, BOB, "quattro");
    let number = last(&mut world.clients[ANN], &ann).number;
    world.clients[ANN].forget_message(id(&ann), number).unwrap();
    world.off.clear();
    world.run();
    assert_eq!(world.texts(BOB, &bob), ["uno", "tre", "quattro"]);

    let missing = world.clients[BOB].forget_message(id(&bob), number + 1000);
    assert_eq!(missing, Err(Error::CannotAnswer));
}

#[test]
fn a_reaction_replaces_the_one_before() {
    let (mut world, ann, bob) = two();
    world.write(ANN, BOB, "ciao");
    world.run();
    let (on_ann, on_bob) = (
        last(&mut world.clients[ANN], &ann).number,
        last(&mut world.clients[BOB], &bob).number,
    );
    let react = |world: &mut World, device: usize, emoji: &str| {
        let (chat, number) = [(&ann, on_ann), (&bob, on_bob)][device];
        world.clients[device]
            .react(id(chat), number, emoji)
            .unwrap();
        world.run();
        let [ann, bob] = [(ANN, &ann), (BOB, &bob)]
            .map(|(device, chat)| reactions(&last(&mut world.clients[device], chat)));
        (ann, bob)
    };
    let none = Vec::<String>::new;
    let some = |list: &[&str]| list.iter().map(|&it| it.to_owned()).collect::<Vec<_>>();
    assert_eq!(
        react(&mut world, BOB, "👍"),
        (some(&["👍"]), some(&["+👍"]))
    );
    assert_eq!(
        react(&mut world, BOB, "❤️"),
        (some(&["❤️"]), some(&["+❤️"]))
    );
    assert_eq!(
        react(&mut world, ANN, "🌊"),
        (some(&["+🌊", "❤️"]), some(&["+❤️", "🌊"]))
    );
    react(&mut world, ANN, "");
    assert_eq!(react(&mut world, BOB, ""), (none(), none()));
    let word = world.clients[BOB].react(id(&bob), on_bob, "no");
    assert_eq!(word, Err(Error::Malformed));
}

#[test]
fn in_a_group_acts_wait_for_their_message() {
    let (mut world, group) = three();
    // Ann writes, but Carl receives it only after what Bob does with it.
    let of_carl = world.group(CARL).queue;
    world.late.insert(of_carl);
    let (gita, chat) = (id(&group).clone(), &group);
    world.clients[ANN].send(&gita, "chi viene?").unwrap();
    world.run();
    let held = world.queues.remove(&of_carl).unwrap();
    world.late.clear();
    let number = last(&mut world.clients[BOB], chat).number;
    world.clients[BOB].react(&gita, number, "🙋").unwrap();
    world.run();
    assert!(world.texts(CARL, chat).is_empty());
    world.queues.insert(of_carl, held);
    world.run();
    let bob = world.person(BOB);
    for device in [ANN, CARL] {
        let message = last(&mut world.clients[device], chat);
        assert_eq!(reactions(&message), ["🙋"]);
        assert!(message.reactions[0].sender.as_ref() == Some(&bob));
    }

    // Not even an administrator can delete what others wrote.
    world.clients[BOB].send(&gita, "io").unwrap();
    world.run();
    let number = last(&mut world.clients[ANN], chat).number;
    let refused = world.clients[ANN].delete_message(&gita, number);
    assert_eq!(refused, Err(Error::CannotAnswer));

    // The same as before with a message deleted before it arrives.
    world.late.insert(of_carl);
    world.clients[BOB].send(&gita, "anzi no").unwrap();
    world.run();
    let held = world.queues.remove(&of_carl).unwrap();
    world.late.clear();
    let number = last(&mut world.clients[BOB], chat).number;
    world.clients[BOB].delete_message(&gita, number).unwrap();
    world.run();
    world.queues.insert(of_carl, held);
    world.run();
    assert!(last(&mut world.clients[CARL], chat).content == Content::Deleted);
    let told = |(_, event): &(usize, Event)| matches!(event, Event::Message(..));
    assert!(!world.events.iter().any(told), "nobody hears of it");
}

#[test]
fn a_document_arrives_as_it_was_and_goes_with_its_message() {
    let (mut world, ann, bob) = two();
    let data: Vec<u8> = (0..700_000_u32).map(|n| n as u8).collect();
    world.clients[ANN]
        .send_file(id(&ann), document("Orario.pdf"), &data, Manner::default())
        .unwrap();
    // Everything but what erases it from the relay.
    while world.step(ANN) > 0 {}
    assert_eq!(world.parts.len(), 2);
    world.run();
    let message = last(&mut world.clients[BOB], &bob);
    let media = message.content.media().unwrap();
    assert_eq!(media.about.name, "Orario.pdf");
    assert_eq!(message.file, Some(FileState::Here));
    assert!(world.clients[BOB].file(message.number) == Ok(data));

    let number = last(&mut world.clients[ANN], &ann).number;
    world.clients[ANN].delete_message(id(&ann), number).unwrap();
    world.run();
    let file = world.clients[BOB].file(message.number);
    assert!(file.err() == Some(Error::NoFile));
}

#[test]
fn a_file_deleted_while_it_arrives_is_erased_from_the_relay() {
    let (mut world, ann, bob) = two();
    let data = vec![7; 700_000];
    world.clients[ANN]
        .send_file(id(&ann), document("a.zip"), &data, Manner::default())
        .unwrap();
    while world.step(ANN) > 0 {}
    // Bob hears of the file, but has not fetched it yet.
    let receive = |world: &mut World| {
        while let Some(envelope) = world.queues.get_mut(&bob.queue).unwrap().pop_front() {
            let client = &mut world.clients[BOB];
            client
                .receive(bob.queue, envelope.id, &envelope.payload)
                .unwrap();
        }
    };
    receive(&mut world);
    let transfer = world.clients[BOB].next_transfer(Direction::Down, &[]);
    assert!(matches!(transfer.unwrap().unwrap().work, Work::Fetch));
    let number = last(&mut world.clients[ANN], &ann).number;
    world.clients[ANN].delete_message(id(&ann), number).unwrap();
    while world.step(ANN) > 0 {}
    receive(&mut world);
    world.run();
    assert!(world.parts.is_empty());
    assert_eq!(
        world.clients[BOB]
            .next_transfer(Direction::Down, &[])
            .map(|it| it.is_none()),
        Ok(true)
    );
}

#[test]
fn the_devices_of_a_person_agree() {
    const PC: usize = 2;
    let (mut world, ann, bob) = two();
    for text in ["uno", "due", "tre"] {
        world.write(BOB, ANN, text);
    }
    world.run();
    let on_phone: Vec<_> = world
        .history(ANN, &ann)
        .iter()
        .map(|it| it.number)
        .collect();
    world.clients[ANN]
        .react(id(&ann), on_phone[0], "👍")
        .unwrap();
    let on_bob = world.history(BOB, &bob)[0].number;
    world.clients[BOB].react(id(&bob), on_bob, "🌊").unwrap();
    world.run();
    world.add();
    world.link(ANN, PC);

    // What was there before comes with its reactions.
    let pc = world.chat(PC, BOB);
    assert_eq!(world.texts(PC, &pc), ["uno", "due", "tre"]);
    let first = |world: &mut World, device, chat| world.history(device, chat).remove(0);
    assert_eq!(reactions(&first(&mut world, PC, &pc)), ["+👍", "🌊"]);

    // And afterwards whatever one of them does.
    let number = first(&mut world, PC, &pc).number;
    world.clients[PC].react(id(&pc), number, "❤️").unwrap();
    let number = last(&mut world.clients[PC], &pc).number;
    world.clients[PC].forget_message(id(&pc), number).unwrap();
    let until = SystemTime::now() + Duration::from_secs(1000);
    world.clients[PC].mute(pc.queue, Some(until)).unwrap();
    world.run();
    assert_eq!(reactions(&first(&mut world, ANN, &ann)), ["+❤️", "🌊"]);
    assert_eq!(reactions(&first(&mut world, BOB, &bob)), ["+🌊", "❤️"]);
    assert_eq!(world.texts(ANN, &ann), ["uno", "due"]);
    assert_eq!(world.texts(BOB, &bob).len(), 3);
    assert!(world.chat(ANN, BOB).muted.is_some());
    assert!(world.chat(BOB, ANN).muted.is_none());

    world.write(PC, BOB, "ops");
    world.run();
    let number = last(&mut world.clients[ANN], &ann).number;
    world.clients[ANN].delete_message(id(&ann), number).unwrap();
    world.run();
    for (device, chat) in [(ANN, &ann), (PC, &pc), (BOB, &bob)] {
        assert!(last(&mut world.clients[device], chat).content == Content::Deleted);
    }
}

#[test]
fn a_chat_is_muted_until_a_time() {
    let (mut world, ann, _) = two();
    let mut muted = |until: Option<SystemTime>| {
        world.clients[ANN].mute(ann.queue, until).unwrap();
        world.chat(ANN, BOB).muted
    };
    let now = SystemTime::now();
    assert!(muted(Some(now + Duration::from_secs(100))).is_some());
    assert!(muted(Some(now - Duration::from_secs(1))).is_none());
    let forever = SystemTime::UNIX_EPOCH + Duration::from_secs(1 << 40);
    assert!(muted(Some(forever)).is_some());
    assert!(muted(None).is_none());
}

#[test]
fn an_invite_that_someone_else_has_used_gets_no_answer() {
    let mut world = World::new(3);
    let invite = world.clients[ANN].invite(&relay()).unwrap();
    for person in [BOB, CARL] {
        world.clients[person].accept(&invite, &relay()).unwrap();
        assert!(!world.clients[person].chats().unwrap()[0].answered);
        // Carl's comes too late, and Ann cannot read it.
        world.run_freely();
    }
    assert!(world.chat(BOB, ANN).answered);
    assert!(world.chat(ANN, BOB).answered);
    assert!(!world.chat(CARL, ANN).answered);
}
