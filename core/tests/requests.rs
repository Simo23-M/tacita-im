//! Writing before the other side has joined, and to someone who has given no invite.

mod common;

use common::relay;
use tacita_core::address::QueueId;
use tacita_core::client::requests::MAX_WAITING;
use tacita_core::client::{Chat, Client, Event};
use tacita_core::content::Content;
use tacita_core::delivery::{Envelope, EnvelopeId};
use tacita_core::invite::{Code, Invite, PublicId};
use tacita_core::store::Store;
use tacita_core::{Error, MAX_REQUEST};

const RELAY: &str = "relay.example";

fn client() -> Client {
    Client::open(Store::in_memory().unwrap()).unwrap()
}

/// Takes everything `from` wants to send.
fn sent_by(from: &mut Client) -> Vec<Envelope> {
    std::iter::from_fn(|| {
        let envelope = from.next_to_send(&[]).unwrap()?;
        from.sent(envelope.id).unwrap();
        Some(envelope)
    })
    .collect()
}

fn receive(client: &mut Client, envelope: &Envelope) -> Option<Event> {
    let (queue, id) = (envelope.to.queue(), envelope.id);
    client.receive(queue, id, &envelope.payload).unwrap()
}

/// Delivers in both directions until there is nothing left.
fn settle(a: &mut Client, b: &mut Client) {
    loop {
        let (from_a, from_b) = (sent_by(a), sent_by(b));
        if from_a.is_empty() && from_b.is_empty() {
            return;
        }
        for (envelopes, to) in [(from_a, &mut *b), (from_b, &mut *a)] {
            for envelope in envelopes {
                let event = receive(to, &envelope);
                assert!(!matches!(event, Some(Event::Refused(_))));
            }
        }
    }
}

fn only_chat(client: &mut Client) -> Chat {
    let mut chats = client.chats().unwrap();
    assert_eq!(chats.len(), 1);
    chats.remove(0)
}

/// Everything in a chat as the app shows it: who wrote it, and whether it waits.
fn texts(client: &mut Client, queue: QueueId) -> Vec<(bool, bool, String)> {
    let chats = client.chats().unwrap();
    let chat = chats.iter().find(|chat| chat.queue == queue).unwrap();
    let mut messages = match &chat.conversation {
        Some(conversation) => client.history(conversation, 100).unwrap(),
        None => Vec::new(),
    };
    messages.extend(client.drafts(queue).unwrap());
    let messages = messages.into_iter().map(|message| match message.content {
        Content::Text(text) => (message.outgoing, message.waiting, text),
        _ => panic!("not a text"),
    });
    messages.collect()
}

fn mine(waiting: bool, text: &str) -> (bool, bool, String) {
    (true, waiting, text.to_owned())
}

fn theirs(text: &str) -> (bool, bool, String) {
    (false, false, text.to_owned())
}

/// Bob has written to Alice's public id, and she has not answered.
fn asked() -> (Client, Client, PublicId, QueueId) {
    let (mut alice, mut bob) = (client(), client());
    let id = alice.publish(&relay(RELAY)).unwrap();
    let queue = bob.request(&id, &relay(RELAY), "Bob", "ciao").unwrap();
    for envelope in sent_by(&mut bob) {
        assert!(receive(&mut alice, &envelope) == Some(Event::Request));
    }
    (alice, bob, id, queue)
}

#[test]
fn what_is_written_on_an_invite_arrives_when_it_is_used() {
    let (mut alice, mut bob) = (client(), client());
    let invite = alice.invite(&relay(RELAY)).unwrap();
    let queue = invite.destination.address().queue();
    alice.write(queue, "one").unwrap();
    alice.write(queue, "two").unwrap();
    assert!(alice.next_to_send(&[]).unwrap().is_none());
    assert_eq!(
        texts(&mut alice, queue),
        [mine(true, "one"), mine(true, "two")]
    );
    // They must not be taken for messages of the history.
    let drafts = alice.drafts(queue).unwrap();
    assert!(drafts.iter().all(|draft| draft.number < 0));
    let last = only_chat(&mut alice).last.unwrap();
    assert!(last.content == Content::Text("two".into()) && last.waiting);

    bob.accept(&invite, &relay(RELAY)).unwrap();
    // The welcome alone is not enough: Alice does not know yet where to write.
    let envelopes = sent_by(&mut bob);
    receive(&mut alice, &envelopes[0]);
    alice.write(queue, "three").unwrap();
    assert_eq!(texts(&mut alice, queue).len(), 3);
    receive(&mut alice, &envelopes[1]);
    assert_eq!(alice.drafts(queue).unwrap().len(), 0);
    assert_eq!(texts(&mut alice, queue)[0], mine(true, "one"));

    settle(&mut alice, &mut bob);
    alice.write(queue, "four").unwrap();
    settle(&mut alice, &mut bob);
    let expected = ["one", "two", "three", "four"];
    assert_eq!(
        texts(&mut alice, queue),
        expected.map(|text| mine(false, text))
    );
    let queue = only_chat(&mut bob).queue;
    assert_eq!(texts(&mut bob, queue), expected.map(theirs));
}

#[test]
fn what_waits_is_deleted_with_the_invite() {
    let mut alice = client();
    let invite = alice.invite(&relay(RELAY)).unwrap();
    let queue = invite.destination.address().queue();
    alice.write(queue, "never mind").unwrap();
    alice.delete_chat(queue).unwrap();
    assert!(alice.chats().unwrap().is_empty());
    assert!(alice.drafts(queue).unwrap().is_empty());
    assert_eq!(alice.write(queue, "x"), Err(Error::UnknownConversation));
}

#[test]
fn there_are_limits_to_what_can_wait() {
    let mut alice = client();
    let invite = alice.invite(&relay(RELAY)).unwrap();
    let queue = invite.destination.address().queue();
    let long = "x".repeat(32 * 1024 + 1);
    assert_eq!(alice.write(queue, &long), Err(Error::TooLong));
    alice.write(queue, &long[1..]).unwrap();
    // Nobody could write on the public id itself.
    let id = alice.publish(&relay(RELAY)).unwrap();
    let public = id.destination.address().queue();
    assert_eq!(alice.write(public, "x"), Err(Error::UnknownConversation));
}

#[test]
fn a_request_is_read_before_it_is_accepted() {
    let (mut alice, mut bob, _, queue) = asked();
    let chat = only_chat(&mut bob);
    assert!(chat.asked && !chat.connected && chat.conversation.is_none());
    // It is not an invite to show to others.
    assert!(bob.invites().unwrap().is_empty());
    assert_eq!(texts(&mut bob, queue), [mine(false, "ciao")]);
    bob.write(queue, "are you there?").unwrap();

    // Alice's public id is not a chat, and neither is a request.
    assert!(alice.chats().unwrap().is_empty());
    let strangers = alice.strangers().unwrap();
    assert_eq!(strangers.len(), 1);
    assert_eq!(strangers[0].name, "Bob");
    assert_eq!(strangers[0].text, "ciao");
    assert_eq!(strangers[0].identity, bob.identity().unwrap());
    assert!(!strangers[0].seen);
    alice.mark_strangers_seen().unwrap();
    assert!(alice.strangers().unwrap()[0].seen);
    // Reading sends nothing.
    assert!(alice.next_to_send(&[]).unwrap().is_none());

    let hers = alice.accept_stranger(strangers[0].number).unwrap();
    assert!(alice.strangers().unwrap().is_empty());
    let chat = only_chat(&mut alice);
    assert!(chat.queue == hers && chat.connected && chat.peer_name == "Bob" && !chat.asked);
    assert_eq!(chat.unread, 1);
    alice.write(hers, "hello").unwrap();
    settle(&mut alice, &mut bob);
    assert_eq!(
        texts(&mut alice, hers),
        [
            theirs("ciao"),
            mine(false, "hello"),
            theirs("are you there?")
        ]
    );
    assert!(only_chat(&mut bob).connected);
    let ciao = [
        mine(false, "ciao"),
        mine(false, "are you there?"),
        theirs("hello"),
    ];
    assert_eq!(texts(&mut bob, queue), ciao);
}

#[test]
fn a_request_waits_like_any_message() {
    let (mut alice, mut bob) = (client(), client());
    let id = alice.publish(&relay(RELAY)).unwrap();
    let queue = bob.request(&id, &relay(RELAY), "", "ciao").unwrap();
    assert_eq!(texts(&mut bob, queue), [mine(true, "ciao")]);
    // Deleted before it could leave, it never does.
    bob.delete_chat(queue).unwrap();
    assert!(bob.next_to_send(&[]).unwrap().is_none());
    bob.request(&id, &relay(RELAY), "", "ciao").unwrap();
}

#[test]
fn nobody_can_insist() {
    let (mut alice, mut bob, id, queue) = asked();
    let again = bob.request(&id, &relay(RELAY), "Bob", "again");
    assert_eq!(again, Err(Error::AlreadyTalking));

    // Unless they delete the first. Then the new one takes its place.
    let number = alice.strangers().unwrap()[0].number;
    alice.mark_strangers_seen().unwrap();
    bob.delete_chat(queue).unwrap();
    let queue = bob.request(&id, &relay(RELAY), "Rob", "again").unwrap();
    settle(&mut alice, &mut bob);
    let strangers = alice.strangers().unwrap();
    assert_eq!(strangers.len(), 1);
    assert_eq!((strangers[0].number, strangers[0].seen), (number, true));
    assert_eq!((&*strangers[0].name, &*strangers[0].text), ("Rob", "again"));

    // The new one also has the invite that works.
    alice.accept_stranger(number).unwrap();
    settle(&mut alice, &mut bob);
    assert!(only_chat(&mut bob).connected);
    let again = bob.request(&id, &relay(RELAY), "Bob", "again");
    assert_eq!(again, Err(Error::AlreadyTalking));
    bob.delete_chat(queue).unwrap();
    bob.request(&id, &relay(RELAY), "Bob", "again").unwrap();
}

#[test]
fn a_refusal_is_silent_and_can_be_final() {
    let (mut alice, mut bob, id, mut queue) = asked();
    for unwanted in [false, true] {
        let number = alice.strangers().unwrap()[0].number;
        alice.refuse_stranger(number, unwanted).unwrap();
        assert!(alice.strangers().unwrap().is_empty());
        assert!(alice.next_to_send(&[]).unwrap().is_none());
        let gone = alice.accept_stranger(number);
        assert_eq!(gone, Err(Error::UnknownConversation));

        bob.delete_chat(queue).unwrap();
        queue = bob.request(&id, &relay(RELAY), "Bob", "please").unwrap();
        settle(&mut alice, &mut bob);
        assert_eq!(alice.strangers().unwrap().len(), usize::from(!unwanted));
    }
}

#[test]
fn whoever_is_blocked_cannot_ask() {
    let (mut alice, mut bob, id, _) = asked();
    let number = alice.strangers().unwrap()[0].number;
    let queue = alice.accept_stranger(number).unwrap();
    settle(&mut alice, &mut bob);
    alice.block(queue).unwrap();
    settle(&mut alice, &mut bob);
    bob.request(&id, &relay(RELAY), "Bob", "please").unwrap();
    settle(&mut alice, &mut bob);
    assert!(alice.strangers().unwrap().is_empty());
}

#[test]
fn whoever_deletes_a_chat_can_ask_again() {
    let (mut alice, mut bob, id, queue) = asked();
    let number = alice.strangers().unwrap()[0].number;
    alice.accept_stranger(number).unwrap();
    settle(&mut alice, &mut bob);
    bob.delete_chat(queue).unwrap();
    settle(&mut alice, &mut bob);
    assert_eq!(alice.chats().unwrap().len(), 1);
    bob.request(&id, &relay(RELAY), "Bob", "sorry").unwrap();
    settle(&mut alice, &mut bob);
    assert_eq!(alice.strangers().unwrap()[0].text, "sorry");
}

#[test]
fn a_new_public_id_replaces_the_old_one() {
    let (mut alice, mut bob, old, _) = asked();
    assert!(alice.public_id().unwrap() == Some(old.clone()));
    let new = alice.publish(&relay(RELAY)).unwrap();
    assert!(new != old && alice.public_id().unwrap() == Some(new.clone()));
    let retired = alice.queues_to_delete().unwrap();
    assert_eq!(retired.len(), 1);
    assert_eq!(&retired[0].address, old.destination.address());

    alice.unpublish().unwrap();
    alice.unpublish().unwrap();
    assert!(alice.public_id().unwrap().is_none());
    assert_eq!(alice.queues_to_delete().unwrap().len(), 2);
    assert!(alice.mailboxes().unwrap().is_empty());
    // What had arrived can still be answered.
    let number = alice.strangers().unwrap()[0].number;
    alice.accept_stranger(number).unwrap();
    settle(&mut alice, &mut bob);
    assert!(only_chat(&mut bob).connected);
}

#[test]
fn some_requests_cannot_be_made() {
    let (mut alice, mut bob) = (client(), client());
    let id = alice.publish(&relay(RELAY)).unwrap();
    let here = relay(RELAY);
    assert_eq!(alice.request(&id, &here, "", "me"), Err(Error::Rejected));
    let elsewhere = bob.request(&id, &relay("other.example"), "", "ciao");
    assert_eq!(elsewhere, Err(Error::OtherRelay));
    let long = "x".repeat(MAX_REQUEST + 1);
    assert_eq!(bob.request(&id, &here, "", &long), Err(Error::TooLong));
    assert!(bob.chats().unwrap().is_empty());
    bob.request(&id, &here, "", &long[1..]).unwrap();
    settle(&mut alice, &mut bob);
    assert_eq!(alice.strangers().unwrap()[0].text, long[1..]);
}

#[test]
fn a_crowd_cannot_fill_the_disk() {
    let mut alice = client();
    let id = alice.publish(&relay(RELAY)).unwrap();
    let mut first = None;
    for number in 0..=MAX_WAITING {
        let mut bob = client();
        bob.request(&id, &relay(RELAY), "", "ciao").unwrap();
        let event = receive(&mut alice, &sent_by(&mut bob)[0]);
        let expected = match number {
            MAX_WAITING => Event::Refused(Error::TooMany),
            _ => Event::Request,
        };
        assert!(event == Some(expected), "{number}");
        first.get_or_insert(bob);
    }
    // Whoever is in already takes no more room.
    let mut bob = first.unwrap();
    let queue = only_chat(&mut bob).queue;
    bob.delete_chat(queue).unwrap();
    bob.request(&id, &relay(RELAY), "", "again").unwrap();
    let event = receive(&mut alice, &sent_by(&mut bob)[0]);
    assert!(event == Some(Event::Request));
    assert_eq!(alice.strangers().unwrap()[0].text, "again");
    assert_eq!(alice.strangers().unwrap().len(), MAX_WAITING as usize);
}

#[test]
fn a_relay_cannot_repeat_a_request() {
    let (mut alice, mut bob) = (client(), client());
    let id = alice.publish(&relay(RELAY)).unwrap();
    bob.request(&id, &relay(RELAY), "", "ciao").unwrap();
    let mut envelope = sent_by(&mut bob).remove(0);
    assert!(receive(&mut alice, &envelope) == Some(Event::Request));
    let number = alice.strangers().unwrap()[0].number;
    alice.refuse_stranger(number, false).unwrap();
    envelope.id = EnvelopeId::random().unwrap();
    assert!(receive(&mut alice, &envelope).is_none());
    assert!(alice.strangers().unwrap().is_empty());
}

#[test]
fn a_group_that_has_not_let_us_in_cannot_be_written_to() {
    let (mut alice, mut bob, _, _) = asked();
    let number = alice.strangers().unwrap()[0].number;
    let queue = alice.accept_stranger(number).unwrap();
    settle(&mut alice, &mut bob);
    let group = alice.create_group(&relay(RELAY), "Trip", "Alice").unwrap();
    let chats = alice.chats().unwrap();
    let contact = chats.iter().find(|chat| chat.queue == queue).unwrap();
    let contact = contact.conversation.clone().unwrap();
    alice.invite_to_group(group, &contact).unwrap();
    settle(&mut alice, &mut bob);
    let id = chats.iter().find(|chat| chat.queue == group).unwrap();
    let id = id.conversation.clone().unwrap();
    let joining = bob.join_group(&id, "Bob").unwrap();
    assert_eq!(bob.write(joining, "x"), Err(Error::NotConnected));
    // Once inside, it works like any other chat.
    alice.write(group, "ciao").unwrap();
    let sent = alice.history(&id, 1).unwrap().remove(0);
    assert!(sent.content == Content::Text("ciao".into()));
}

#[test]
fn a_code_is_found_in_the_message_around_it() {
    let mut alice = client();
    let invite = alice.invite(&relay(RELAY)).unwrap();
    let id = alice.publish(&relay(RELAY)).unwrap();
    for (text, code) in [
        (invite.to_string(), Code::Invite(invite.clone())),
        (id.to_string(), Code::PublicId(id.clone())),
    ] {
        for around in [
            text.clone(),
            format!("Hi!\n{text}\nBye"),
            format!(" {text} "),
        ] {
            assert_eq!(Code::find(&around), Ok(code.clone()));
        }
        for width in [20, 76, 300] {
            let lines: Vec<_> = text.as_bytes().chunks(width).collect();
            let broken = String::from_utf8(lines.join(&b"\r\n"[..])).unwrap();
            let found = Code::find(&format!("Hi!\n{broken}\n"));
            assert_eq!(found, Ok(code.clone()));
        }
        assert_eq!(Code::find(&text[1..]), Err(Error::Malformed));
        assert_eq!(Code::find(&format!("{text}!")), Err(Error::Malformed));
    }
    // An older version of Tacita says that it does not know this kind.
    assert_eq!(id.to_string().parse::<Invite>(), Err(Error::Unsupported));
    assert_eq!(
        invite.to_string().parse::<PublicId>(),
        Err(Error::Unsupported)
    );
    let longer = format!("{id}AAAAAAAA");
    assert_eq!(longer.parse::<PublicId>(), Err(Error::Malformed));
}
