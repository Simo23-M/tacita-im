//! That each action is saved completely or not at all.

mod common;

use common::relay;
use tacita_core::Error;
use tacita_core::address::QueueId;
use tacita_core::client::{Client, Event};
use tacita_core::content::{Content, MAX_PICTURE};
use tacita_core::delivery::{Envelope, EnvelopeId, Outbox};
use tacita_core::device::{ConversationId, Device};
use tacita_core::mailbox::{Destination, Mailbox};
use tacita_core::store::{Store, Transaction};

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
    let queue = envelope.to.queue();
    client
        .receive(queue, envelope.id, &envelope.payload)
        .unwrap()
}

fn connected() -> (Client, Client, ConversationId) {
    let (mut alice, mut bob) = (client(), client());
    let invite = alice.invite(&relay(RELAY)).unwrap();
    let conversation = bob.accept(&invite, &relay(RELAY)).unwrap();
    let envelopes = sent_by(&mut bob);
    assert!(receive(&mut alice, &envelopes[0]).is_none());
    let connected = Event::Connected(conversation.clone());
    assert!(receive(&mut alice, &envelopes[1]) == Some(connected));
    // Alice says that it was she who had made it.
    for envelope in sent_by(&mut alice) {
        receive(&mut bob, &envelope);
    }
    (alice, bob, conversation)
}

fn is_text(event: Option<Event>, expected: &str) -> bool {
    matches!(event, Some(Event::Message(_, Content::Text(text))) if text == expected)
}

#[test]
fn a_repeated_envelope_has_no_effect() {
    let (mut alice, mut bob, conversation) = connected();
    bob.send(&conversation, "ciao").unwrap();
    let envelope = sent_by(&mut bob).remove(0);
    assert!(is_text(receive(&mut alice, &envelope), "ciao"));
    assert!(receive(&mut alice, &envelope).is_none());
    assert_eq!(alice.history(&conversation, 10).unwrap().len(), 1);
}

#[test]
fn a_refused_envelope_does_not_block_the_genuine_one() {
    let (mut alice, mut bob, conversation) = connected();
    bob.send(&conversation, "ciao").unwrap();
    let envelope = sent_by(&mut bob).remove(0);

    // Same id, altered contents: a relay can do this.
    let mut altered = envelope.clone();
    *altered.payload.last_mut().unwrap() ^= 1;
    let refused = Event::Refused(Error::Rejected);
    assert!(receive(&mut alice, &altered) == Some(refused));
    assert!(is_text(receive(&mut alice, &envelope), "ciao"));
}

#[test]
fn an_envelope_for_an_unknown_queue_has_no_effect() {
    let (mut alice, mut bob, conversation) = connected();
    bob.send(&conversation, "ciao").unwrap();
    let envelope = sent_by(&mut bob).remove(0);
    let unknown = QueueId::random().unwrap();
    let result = alice.receive(unknown, envelope.id, &envelope.payload);
    assert!(result == Ok(None));
    // In particular, its id has not been noted as already seen.
    assert!(is_text(receive(&mut alice, &envelope), "ciao"));
}

#[test]
fn a_text_that_cannot_be_delivered_is_not_queued() {
    let (mut alice, mut bob, conversation) = connected();
    let longest = "x".repeat(32 * 1024);
    let result = bob.send(&conversation, &format!("{longest}x"));
    assert_eq!(result, Err(Error::TooLong));
    assert_eq!(bob.unsent(), Ok(0));

    bob.send(&conversation, &longest).unwrap();
    let envelope = sent_by(&mut bob).remove(0);
    assert!(envelope.payload.len() <= 64 * 1024); // the relay's limit
    assert!(is_text(receive(&mut alice, &envelope), &longest));
}

#[test]
fn nothing_can_be_sent_before_the_other_side_can_receive() {
    let (mut alice, mut bob) = (client(), client());
    let invite = alice.invite(&relay(RELAY)).unwrap();
    let conversation = bob.accept(&invite, &relay(RELAY)).unwrap();
    let envelopes = sent_by(&mut bob);
    let too_early = alice.send(&conversation, "x");
    assert_eq!(too_early, Err(Error::UnknownConversation));
    receive(&mut alice, &envelopes[0]);
    let too_early = alice.send(&conversation, "x");
    assert_eq!(too_early, Err(Error::NotConnected));
    receive(&mut alice, &envelopes[1]);
    alice.send(&conversation, "x").unwrap();
}

#[test]
fn a_failed_accept_leaves_nothing_behind() {
    let (mut alice, mut bob) = (client(), client());
    let mut invite = alice.invite(&relay(RELAY)).unwrap();
    assert_eq!(
        bob.accept(&invite, &relay("other.example")),
        Err(Error::OtherRelay)
    );
    *invite.key_package.last_mut().unwrap() ^= 1;
    assert_eq!(bob.accept(&invite, &relay(RELAY)), Err(Error::Rejected));
    assert!(bob.mailboxes().unwrap().is_empty());
    assert!(bob.conversations().unwrap().is_empty());
    assert_eq!(bob.unsent(), Ok(0));
}

#[test]
fn history_returns_the_latest_messages_in_order() {
    let (_, mut bob, conversation) = connected();
    for text in ["one", "two", "three"] {
        bob.send(&conversation, text).unwrap();
    }
    let texts: Vec<_> = bob.history(&conversation, 2).unwrap();
    let texts: Vec<_> = texts.into_iter().map(|message| message.content).collect();
    assert!(texts == ["two", "three"].map(|text| Content::Text(text.into())));
}

/// A contact with modified software, who can send any content.
struct Modified {
    store: Store,
    victim: Client,
    to: Destination,
    conversation: ConversationId,
}

impl Modified {
    fn joined() -> Self {
        let mut victim = client();
        let invite = victim.invite(&relay(RELAY)).unwrap();
        let mut store = Store::in_memory().unwrap();
        let (conversation, welcome) = store
            .transaction(|db| {
                Device::open(db)?.start_conversation(&invite.identity, &invite.key_package)
            })
            .unwrap();
        let mut this = Self {
            store,
            victim,
            to: invite.destination,
            conversation,
        };
        assert!(this.deliver(&welcome).is_none());
        this
    }

    fn deliver(&mut self, message: &[u8]) -> Option<Event> {
        let payload = self.to.seal(message).unwrap();
        let id = EnvelopeId::random().unwrap();
        self.victim
            .receive(self.to.address().queue(), id, &payload)
            .unwrap()
    }

    fn encrypt(&mut self, content: &[u8]) -> Vec<u8> {
        let work = |db: &Transaction| Device::open(db)?.encrypt(&self.conversation, content);
        self.store.transaction(work).unwrap()
    }

    fn send(&mut self, content: &[u8]) -> Option<Event> {
        let message = self.encrypt(content);
        self.deliver(&message)
    }
}

fn reply_address(host: &str) -> Vec<u8> {
    let mailbox = Mailbox::new(&relay(host)).unwrap();
    Content::ReplyAddress(mailbox.destination().unwrap()).encode()
}

#[test]
fn a_peer_cannot_choose_another_relay_or_move_the_conversation_later() {
    let mut peer = Modified::joined();
    let elsewhere = peer.send(&reply_address("evil.example"));
    assert!(elsewhere == Some(Event::Refused(Error::OtherRelay)));
    let first = peer.send(&reply_address(RELAY));
    assert!(matches!(first, Some(Event::Connected(_))));
    let conversation = peer.conversation.clone();
    peer.victim.send(&conversation, "before").unwrap();
    let before = peer.victim.next_to_send(&[]).unwrap().unwrap();
    peer.victim.sent(before.id).unwrap();

    let second = peer.send(&reply_address(RELAY));
    assert!(second == Some(Event::Refused(Error::Rejected)));
    peer.victim.send(&conversation, "after").unwrap();
    let after = peer.victim.next_to_send(&[]).unwrap().unwrap();
    assert_eq!(after.to, before.to);
}

#[test]
fn a_peer_cannot_send_a_name_that_deceives() {
    let mut peer = Modified::joined();
    let name = Content::Name(format!("Bob\n\u{202e}{}", "x".repeat(1000)));
    assert!(matches!(peer.send(&name.encode()), Some(Event::Named(_))));
    let shown = peer.victim.chats().unwrap().remove(0).peer_name;
    assert_eq!(shown, format!("Bob{}", "x".repeat(57)));
}

#[test]
fn the_key_of_unsupported_content_is_still_used_up() {
    let mut peer = Modified::joined();
    let message = peer.encrypt(&[200, 1, 2]);
    let unsupported = Event::Refused(Error::Unsupported);
    assert!(peer.deliver(&message) == Some(unsupported));
    // Forward secrecy: the same message cannot be decrypted a second time.
    assert!(peer.deliver(&message) == Some(Event::Refused(Error::Rejected)));
}

#[test]
fn undone_work_leaves_no_trace() {
    let mut store = Store::in_memory().unwrap();
    let mailbox = Mailbox::new(&relay(RELAY)).unwrap();
    let to = mailbox.destination().unwrap();
    let failed: Result<(), _> = store.transaction(|db| {
        Outbox::new(db).push(&to, b"x")?;
        Device::open(db)?.key_package()?;
        Err(Error::Rejected)
    });
    assert_eq!(failed, Err(Error::Rejected));
    assert_eq!(store.transaction(|db| Outbox::new(db).count()), Ok(0));
}

#[test]
fn each_chat_counts_its_own_unread_messages() {
    let mut alice = client();
    let mut friends = [client(), client()];
    let conversations = friends.each_mut().map(|friend| {
        let invite = alice.invite(&relay(RELAY)).unwrap();
        let conversation = friend.accept(&invite, &relay(RELAY)).unwrap();
        for envelope in sent_by(friend) {
            receive(&mut alice, &envelope);
        }
        conversation
    });
    let unread = |alice: &mut Client| -> Vec<u32> {
        let chats = alice.chats().unwrap();
        chats.iter().map(|chat| chat.unread).collect()
    };
    let mut write = |alice: &mut Client, friend: usize, text: &str| {
        friends[friend].send(&conversations[friend], text).unwrap();
        for envelope in sent_by(&mut friends[friend]) {
            receive(alice, &envelope);
        }
    };
    assert_eq!(unread(&mut alice), [0, 0]);

    write(&mut alice, 0, "one");
    write(&mut alice, 1, "two");
    write(&mut alice, 0, "three");
    assert_eq!(unread(&mut alice), [2, 1]);

    let first = alice.chats().unwrap()[0].queue;
    alice.mark_read(first).unwrap();
    assert_eq!(unread(&mut alice), [0, 1]);

    // One's own messages are never unread.
    alice.send(&conversations[0], "four").unwrap();
    assert_eq!(unread(&mut alice), [0, 1]);
    write(&mut alice, 0, "five");
    assert_eq!(unread(&mut alice), [1, 1]);

    let missing = QueueId::from_bytes([0; 16]);
    assert_eq!(alice.mark_read(missing), Err(Error::UnknownConversation));
}

#[test]
fn the_list_of_chats_follows_each_one() {
    let (mut alice, mut bob) = (client(), client());
    let invite = alice.invite(&relay(RELAY)).unwrap();
    let waiting = alice.chats().unwrap().remove(0);
    assert_eq!(waiting.queue, invite.destination.address().queue());
    assert!(waiting.conversation.is_none() && !waiting.connected);
    alice.rename(waiting.queue, "Bob").unwrap();

    let conversation = bob.accept(&invite, &relay(RELAY)).unwrap();
    assert!(bob.chats().unwrap()[0].connected);
    let envelopes = sent_by(&mut bob);
    receive(&mut alice, &envelopes[0]);
    // The other side is known, but not yet where to write to them.
    assert!(!alice.chats().unwrap()[0].connected);
    receive(&mut alice, &envelopes[1]);

    alice.invite(&relay(RELAY)).unwrap();
    alice.send(&conversation, "ciao").unwrap();
    let chats = alice.chats().unwrap();
    assert_eq!(chats.len(), 2);
    assert!(chats[0].connected && chats[0].name == "Bob");
    assert!(chats[0].conversation == Some(conversation));
    assert!(matches!(&chats[0].last, Some(message) if message.outgoing));
    assert!(chats[1].name.is_empty() && chats[1].last.is_none());

    let unknown = QueueId::random().unwrap();
    assert_eq!(alice.rename(unknown, "x"), Err(Error::UnknownConversation));
}

#[test]
fn a_message_waits_until_the_relay_has_it() {
    let (mut alice, mut bob, conversation) = connected();
    bob.send(&conversation, "one").unwrap();
    bob.send(&conversation, "two").unwrap();
    let waiting = |client: &mut Client| -> Vec<bool> {
        let history = client.history(&conversation, 10).unwrap();
        history.iter().map(|message| message.waiting).collect()
    };
    assert_eq!(waiting(&mut bob), [true, true]);
    let first = bob.next_to_send(&[]).unwrap().unwrap();
    bob.sent(first.id).unwrap();
    assert_eq!(waiting(&mut bob), [false, true]);
    receive(&mut alice, &first);
    assert_eq!(waiting(&mut alice), [false]);
}

fn queue_of(client: &mut Client) -> QueueId {
    client.chats().unwrap()[0].queue
}

#[test]
fn deleting_a_chat_tells_the_other_side_but_sends_nothing_else() {
    let (mut alice, mut bob, conversation) = connected();
    let queue = queue_of(&mut alice);
    alice.send(&conversation, "on second thought").unwrap();
    bob.send(&conversation, "too late").unwrap();
    let late = bob.next_to_send(&[]).unwrap().unwrap();

    alice.delete_chat(queue).unwrap();
    assert!(alice.chats().unwrap().is_empty() && alice.mailboxes().unwrap().is_empty());
    assert!(!alice.receives_on(queue).unwrap());
    assert_eq!(
        alice.delete_chat(queue).err(),
        Some(Error::UnknownConversation)
    );
    let retired = alice.queues_to_delete().unwrap();
    assert!(retired.len() == 1 && retired[0].address.queue() == queue);
    // What was already on its way is not a problem.
    assert!(receive(&mut alice, &late).is_none());

    let sent = sent_by(&mut alice);
    assert_eq!(sent.len(), 1);
    assert!(receive(&mut bob, &sent[0]) == Some(Event::Closed(conversation.clone())));

    // Bob keeps his copy. His text stays there, never sent, and holds up nothing.
    let chat = bob.chats().unwrap().remove(0);
    assert!(chat.closed && chat.last.is_some_and(|message| message.waiting));
    assert!(bob.next_to_send(&[]).unwrap().is_none());
    assert_eq!(bob.unsent(), Ok(0));
    assert_eq!(bob.send(&conversation, "hello?"), Err(Error::Closed));

    // There is nobody left to tell.
    let queue = queue_of(&mut bob);
    bob.delete_chat(queue).unwrap();
    assert!(bob.next_to_send(&[]).unwrap().is_none());
    assert!(bob.chats().unwrap().is_empty());
}

#[test]
fn a_chat_deleted_before_anything_was_sent_still_closes_properly() {
    let (mut alice, mut bob) = (client(), client());
    let invite = alice.invite(&relay(RELAY)).unwrap();
    let conversation = bob.accept(&invite, &relay(RELAY)).unwrap();
    bob.send(&conversation, "never mind").unwrap();
    let queue = queue_of(&mut bob);
    bob.delete_chat(queue).unwrap();

    let events: Vec<_> = sent_by(&mut bob)
        .iter()
        .map(|envelope| receive(&mut alice, envelope))
        .collect();
    let connected = Event::Connected(conversation.clone());
    let expected = [None, Some(connected), Some(Event::Closed(conversation))];
    assert!(events == expected);
}

#[test]
fn a_deleted_invite_cannot_be_used() {
    let (mut alice, mut bob) = (client(), client());
    let invite = alice.invite(&relay(RELAY)).unwrap();
    let queue = queue_of(&mut alice);
    alice.delete_chat(queue).unwrap();
    assert!(alice.invites().unwrap().is_empty());
    assert!(alice.next_to_send(&[]).unwrap().is_none());

    let conversation = bob.accept(&invite, &relay(RELAY)).unwrap();
    bob.send(&conversation, "ciao").unwrap();
    // The queue may appear later, so Bob insists...
    let welcome = bob.next_to_send(&[]).unwrap().unwrap();
    assert_eq!(bob.undeliverable(welcome.id), Ok(false));
    assert_eq!(bob.unsent(), Ok(3));
    // ...until he deletes the chat too.
    let queue = queue_of(&mut bob);
    bob.delete_chat(queue).unwrap();
    while let Some(envelope) = bob.next_to_send(&[]).unwrap() {
        assert_eq!(bob.undeliverable(envelope.id), Ok(true));
    }
}

#[test]
fn deleting_one_chat_leaves_the_others_alone() {
    let (mut alice, mut bob, conversation) = connected();
    let invite = alice.invite(&relay(RELAY)).unwrap();
    bob.send(&conversation, "ciao").unwrap();
    for envelope in sent_by(&mut bob) {
        receive(&mut alice, &envelope);
    }
    alice.send(&conversation, "waiting").unwrap();
    alice
        .delete_chat(invite.destination.address().queue())
        .unwrap();

    assert_eq!(alice.history(&conversation, 10).unwrap().len(), 2);
    let envelope = sent_by(&mut alice).remove(0);
    assert_eq!(alice.undeliverable(envelope.id), Ok(false));
    assert!(is_text(receive(&mut bob, &envelope), "waiting"));
}

#[test]
fn a_message_from_a_later_version_is_not_lost_in_silence() {
    let mut peer = Modified::joined();
    peer.send(&reply_address(RELAY));
    // One with a kind that is not known yet, and a file of a kind that is not either.
    let photo = [&[65, 0][..], &[99, 0], &[0; 100]].concat();
    for message in [
        &[100, 1, 2][..],
        &photo,
        &[&[64][..], &[7; 16], &[100]].concat(),
    ] {
        let event = peer.send(message);
        assert!(matches!(event, Some(Event::Message(_, Content::Later))));
    }
    assert_eq!(peer.victim.chats().unwrap()[0].unread, 3);
    let conversation = peer.conversation.clone();
    let history = peer.victim.history(&conversation, 9).unwrap();
    assert!(
        history
            .iter()
            .all(|it| it.content == Content::Later && !it.outgoing)
    );
}

#[test]
fn a_peer_cannot_send_what_each_device_writes_for_itself() {
    let mut peer = Modified::joined();
    let spent = [132, 0];
    let answer = |body: &[u8]| [&[64][..], &[7; 16], body].concat();
    assert!(peer.send(&spent) == Some(Event::Refused(Error::Rejected)));
    assert!(peer.send(&answer(&spent)) == Some(Event::Refused(Error::Rejected)));
    // An answer is a message, and not anything else.
    let malformed = Some(Event::Refused(Error::Malformed));
    assert!(peer.send(&answer(&answer(&[0, b'x']))) == malformed);
    assert!(peer.send(&answer(&[2])) == malformed);
    assert!(peer.send(&[9, 1, 2, 3]) == malformed);
    let large = [&[10][..], &vec![1; MAX_PICTURE + 1]].concat();
    assert!(peer.send(&large) == Some(Event::Refused(Error::Rejected)));
    assert!(peer.victim.chats().unwrap()[0].picture.is_none());
}

#[test]
fn a_peer_can_confirm_only_what_it_was_sent() {
    let (mut alice, mut bob, conversation) = connected();
    alice.send(&conversation, "from alice").unwrap();
    let text = sent_by(&mut alice).remove(0);
    receive(&mut bob, &text);
    // Bob names everything that he can, his own messages too.
    bob.send(&conversation, "from bob").unwrap();
    for envelope in sent_by(&mut bob) {
        receive(&mut alice, &envelope);
    }
    let history = alice.history(&conversation, 9).unwrap();
    let states: Vec<_> = history.iter().map(|it| (it.outgoing, it.arrived)).collect();
    assert_eq!(states, [(true, Some(true)), (false, None)]);
}
