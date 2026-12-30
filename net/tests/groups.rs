//! Groups of real clients on a real relay.

mod common;

use std::time::{Duration, Instant};

use common::{User, connect, start_relay};
use tacita_core::client::groups::{Group, GroupChange};
use tacita_core::client::{Chat, Client};
use tacita_core::content::Content;
use tacita_core::device::ConversationId;
use tacita_core::poll::{Choices, Poll};
use tacita_net::messenger::Error;
use tacita_net::relay;
use tacita_relay::tls::RelayKey;

fn until(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !done() {
        assert!(Instant::now() < deadline, "still waiting: {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn entry(user: &User) -> Option<Chat> {
    let mut chats = user.chats().into_iter();
    chats.find(|chat| chat.group.is_some())
}

fn group(user: &User) -> Option<Group> {
    let queue = entry(user)?.queue;
    user.messenger
        .with_client(|client| client.group(queue))
        .ok()
}

fn members(user: &User) -> usize {
    group(user).map_or(0, |group| group.people.iter().filter(|p| p.member).count())
}

fn texts(user: &User, group: &ConversationId) -> Vec<String> {
    let history = user
        .messenger
        .with_client(|client| client.history(group, 100));
    let text = |message: tacita_core::client::Message| match message.content {
        Content::Text(text) => Some(text),
        Content::With(_, content) => match *content {
            Content::Text(text) => Some(text),
            _ => None,
        },
        _ => None,
    };
    history.unwrap().into_iter().filter_map(text).collect()
}

/// `from` invites the person in one of their chats, who accepts.
fn add(from: &User, chat: usize, to: &User, id: &ConversationId, name: &str) {
    let contact = from.chats()[chat].conversation.clone().unwrap();
    let queue = entry(from).unwrap().queue;
    from.messenger.invite_to_group(queue, &contact).unwrap();
    let can_join = |client: &mut Client| client.can_join(id);
    until("the invite", || to.messenger.with_client(can_join).unwrap());
    to.messenger.join_group(id, name).unwrap();
    until("the welcome", || members(to) > 0);
}

#[test]
fn a_group_works_from_beginning_to_end() {
    let (_runtime, relay) = start_relay("127.0.0.1:0", &RelayKey::generate().unwrap());
    let (alice, bob, carol) = (User::new(), User::new(), User::new());
    connect(&relay, &alice, &bob);
    connect(&relay, &alice, &carol);
    let queue = alice
        .messenger
        .create_group(&relay, "Gita", "Alice")
        .unwrap();
    let id = entry(&alice).unwrap().conversation.unwrap();
    add(&alice, 0, &bob, &id, "Bob");
    add(&alice, 1, &carol, &id, "Carol");
    until("Bob to know Carol", || members(&bob) == 3);

    // Two administrators change different things at the same time.
    let bob_is = |user: &User| {
        let people = group(user).unwrap().people.into_iter();
        people
            .into_iter()
            .find(|person| person.name == "Bob")
            .unwrap()
    };
    let appoint = GroupChange::Admin(bob_is(&alice).identity, true);
    alice.messenger.change_group(queue, &appoint).unwrap();
    until("Bob's new role", || bob_is(&bob).admin);
    let (rename, open) = (GroupChange::Rename("Mare".into()), GroupChange::Open(true));
    alice.messenger.change_group(queue, &rename).unwrap();
    let bob_queue = entry(&bob).unwrap().queue;
    bob.messenger.change_group(bob_queue, &open).unwrap();
    for user in [&alice, &bob, &carol] {
        until("both changes", || {
            let group = group(user).unwrap();
            group.name == "Mare" && group.open && !group.changing
        });
    }

    // Everyone writes at once, and the keys change while they do.
    for user in [&alice, &bob, &carol] {
        for number in 0..5 {
            user.messenger.send(&id, &format!("{number}")).unwrap();
        }
    }
    for user in [&alice, &bob, &carol] {
        until("every message", || texts(user, &id).len() == 15);
    }

    bob.messenger.delete_chat(bob_queue).unwrap();
    for user in [&alice, &carol] {
        until("Bob to leave", || members(user) == 2);
    }
    alice.messenger.send(&id, "ciao Carol").unwrap();
    until("the last message", || texts(&carol, &id).len() == 16);
    until("nothing left to send", || alice.unsent() == 0);
}

#[test]
fn a_member_who_was_away_catches_up() {
    let folder = tempfile::tempdir().unwrap();
    let path = |name| folder.path().join(name);
    let (_runtime, relay) = start_relay("127.0.0.1:0", &RelayKey::generate().unwrap());
    let (alice, bob) = (User::new(), User::open(&path("bob")));
    connect(&relay, &alice, &bob);
    let queue = alice
        .messenger
        .create_group(&relay, "Gita", "Alice")
        .unwrap();
    let id = entry(&alice).unwrap().conversation.unwrap();
    add(&alice, 0, &bob, &id, "Bob");
    drop(bob);
    for name in ["Mare", "Monti", "Lago"] {
        let rename = GroupChange::Rename(name.into());
        alice.messenger.change_group(queue, &rename).unwrap();
        alice.messenger.send(&id, name).unwrap();
        until("the change", || !group(&alice).unwrap().changing);
    }
    let bob = User::open(&path("bob"));
    until("the messages", || {
        texts(&bob, &id) == ["Mare", "Monti", "Lago"]
    });
    until("the last name", || group(&bob).unwrap().name == "Lago");
}

#[test]
fn a_relay_without_slots_is_recognised() {
    let (_runtime, relay) = common::start_old_relay("/s/");
    let user = User::new();
    let error = user.messenger.create_group(&relay, "Gita", "Alice");
    assert!(matches!(error, Err(Error::Relay(relay::Error::TooOld))));
    assert!(user.chats().is_empty());
}

#[test]
fn a_group_corrects_calls_and_votes() {
    let (_runtime, relay) = start_relay("127.0.0.1:0", &RelayKey::generate().unwrap());
    let (alice, bob) = (User::new(), User::new());
    connect(&relay, &alice, &bob);
    let queue = alice
        .messenger
        .create_group(&relay, "Gita", "Alice")
        .unwrap();
    let id = entry(&alice).unwrap().conversation.unwrap();
    add(&alice, 0, &bob, &id, "Bob");

    let people = group(&alice).unwrap().people;
    let called = people.iter().find(|person| person.name == "Bob").unwrap();
    let say = |text| {
        alice
            .messenger
            .say(&id, text, None, std::slice::from_ref(&called.identity))
    };
    say("@Bob a che ora?").unwrap();
    until("the call", || entry(&bob).unwrap().mentioned);

    let find = |client: &mut Client| client.search("ora", None, 9);
    let found = alice.messenger.with_client(find).unwrap();
    let number = found[0].message.number;
    assert!(found[0].queue == queue);
    alice
        .messenger
        .change(|client| client.edit(&id, number, "@Bob a che ora domani?"))
        .unwrap();
    until("the correction", || {
        texts(&bob, &id) == ["@Bob a che ora domani?"]
    });

    let options = ["7".into(), "8".into()];
    let poll = Poll::new("A che ora?", &options, false).unwrap();
    alice.messenger.ask(&id, poll, None).unwrap();
    let poll_of = |user: &User| {
        let last = entry(user).unwrap().last;
        last.filter(|it| matches!(it.content.body(), Content::Poll(_)))
    };
    until("the question", || poll_of(&bob).is_some());
    let asked = poll_of(&bob).unwrap().number;
    let choice = Choices::new(&[1]).unwrap();
    bob.messenger
        .change(|client| client.vote(&id, asked, choice))
        .unwrap();
    until("Bob's vote", || {
        poll_of(&alice)
            .unwrap()
            .votes
            .iter()
            .any(|vote| vote.choices == choice && vote.sender.as_ref() == Some(&called.identity))
    });

    // It goes also to the chat that they have without the others.
    let alone = alice.chats()[0].queue;
    alice.messenger.forward(number, &[alone]).unwrap();
    until("the same words elsewhere", || {
        let last = bob.chats()[0].last.clone();
        last.is_some_and(|it| {
            it.content
                .extras()
                .is_some_and(|it| it.forwarded && it.mentions.is_empty())
        })
    });
}
