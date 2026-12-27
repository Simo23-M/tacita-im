//! Groups of real clients on a real relay.

mod common;

use std::time::{Duration, Instant};

use common::{User, connect, start_relay};
use tacita_core::client::groups::{Group, GroupChange};
use tacita_core::client::{Chat, Client};
use tacita_core::content::Content;
use tacita_core::device::ConversationId;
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
    let key = RelayKey::generate().unwrap();
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let tcp = runtime.block_on(tokio::net::TcpListener::bind("127.0.0.1:0"));
    let tcp = tcp.unwrap();
    let host = tcp.local_addr().unwrap().to_string();
    let clients = tacita_relay::limits::Clients::new(tacita_relay::limits::Limits::default());
    let listener = tacita_relay::tls::TlsListener::new(tcp, &key, clients).unwrap();
    runtime.spawn(tacita_relay::serve(listener, axum::Router::new()));

    let relay = tacita_core::address::RelayAddress::new(key.public(), &host).unwrap();
    let user = User::new();
    let error = user.messenger.create_group(&relay, "Gita", "Alice");
    assert!(matches!(error, Err(Error::Relay(relay::Error::TooOld))));
    assert!(user.chats().is_empty());
}
