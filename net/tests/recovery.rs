//! Losing every device, and being the same person again. See ADR 0042.

mod common;

use std::path::Path;

use common::{User, connect, link_new, start_global_relay, start_relay};
use tacita_core::address::RelayAddress;
use tacita_core::client::groups::GroupChange;
use tacita_core::client::nickname::{self, Found};
use tacita_core::client::recovery::Recovery;
use tacita_core::client::requests::Stranger;
use tacita_core::client::{Chat, Client, Event};
use tacita_core::content::Content;
use tacita_core::nickname::Nickname;
use tacita_core::recovery::RecoveryKey;
use tacita_core::store::{Secret, Store};
use tacita_net::messenger::{Error, Update};
use tacita_relay::tls::RelayKey;

fn name(text: &str) -> Nickname {
    text.parse().unwrap()
}

/// Someone registered, whose device can be turned off.
fn register(path: &Path, global: &RelayAddress, text: &str) -> User {
    let mut client = open(path);
    client.set_global(Some(global)).unwrap();
    client.set_profile_name("Ann").unwrap();
    let user = User::start(client);
    user.messenger.take_nickname(global, &name(text)).unwrap();
    user
}

fn open(path: &Path) -> Client {
    Client::open(Store::open(path, &Secret::Key([7; 32])).unwrap()).unwrap()
}

fn state(user: &User) -> nickname::User {
    user.messenger.with_client(Client::user).unwrap()
}

fn find(user: &User, text: &str) -> Option<Found> {
    let answers = user.messenger.find(&name(text)).unwrap();
    answers.into_iter().next().unwrap().found.unwrap()
}

fn strangers(user: &User) -> Vec<Stranger> {
    user.messenger.with_client(Client::strangers).unwrap()
}

fn told(user: &User) {
    user.wait_until(|user| {
        let waiting = |client: &mut Client| {
            Ok(client.recovery_to_save()?.is_some()
                || client.nickname_to_renew()?.is_some()
                || !client.recoveries_to_forget()?.is_empty())
        };
        !user.messenger.with_client(waiting).unwrap()
    });
}

fn open_chats(user: &User) -> Vec<Chat> {
    let mut chats = user.chats();
    chats.retain(|chat| !chat.closed && chat.group.is_none());
    chats
}

#[test]
fn a_person_comes_back_and_their_friends_find_them() {
    let (_runtime, global) = start_global_relay();
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("ann.db");
    let ann = register(&path, &global, "ann");
    let person = ann.messenger.with_client(Client::person).unwrap();
    let (bob, cat) = (User::on(&global), User::on(&global));
    for (friend, text) in [(&bob, "bob"), (&cat, "cat")] {
        connect(&global, &ann, friend);
        friend
            .messenger
            .take_nickname(&global, &name(text))
            .unwrap();
        let chat = friend.chats().remove(0);
        let verify = |client: &mut Client| {
            client.rename(chat.queue, "Annina")?;
            client.set_verified(chat.conversation.as_ref().unwrap(), true)
        };
        friend.messenger.with_client(verify).unwrap();
    }
    // Bob reads from a computer too.
    let pc = link_new(&global, &bob, User::on(&global));
    pc.wait_until(|pc| open_chats(pc).len() == 1);
    let key = ann.messenger.create_recovery().unwrap();
    drop(ann);

    let new = User::on(&global);
    new.messenger.recover(&key).unwrap();
    assert!(state(&new) == nickname::User::Registered && new.chats().is_empty());
    assert_eq!(new.messenger.with_client(Client::person).unwrap(), person);
    told(&new);

    // She writes to both, who still have the chat with the device that she has lost.
    for (friend, text) in [(&bob, "bob"), (&cat, "cat")] {
        let found = find(&new, text).unwrap();
        let asked = new.messenger.request(&found.id, &global, "Ann", "it is me");
        asked.unwrap();
        friend.wait(|update| matches!(update, Update::Received(Event::Request)).then_some(()));
        let strangers = strangers(friend);
        assert!(strangers[0].identity == person && open_chats(friend).len() == 1);
        friend
            .messenger
            .accept_stranger(strangers[0].number)
            .unwrap();
        // The new one takes the place of the old, which can be read. They have already
        // compared the codes with her.
        let chats = open_chats(friend);
        assert!(chats.len() == 1 && chats[0].verified && chats[0].name == "Annina");
        assert_eq!(friend.chats().len(), 2);
        assert_eq!(find(friend, "ann").unwrap().chat, Some(chats[0].queue));
    }
    let connected = |user: &User| {
        let chats = open_chats(user).into_iter();
        chats.filter(|chat| chat.connected).count()
    };
    new.wait_until(|new| connected(new) == 2);
    pc.wait_until(|pc| pc.chats().len() == 2 && connected(pc) == 1);
    let queue = open_chats(&bob)[0].queue;

    // The device that was lost turns on again.
    let ann = User::start(open(&path));
    ann.wait_until(|ann| state(ann) == nickname::User::Moved);
    ann.wait_until(|ann| open_chats(ann).is_empty());
    assert!(ann.messenger.take_nickname(&global, &name("ann2")).is_err());
    told(&new);
    assert_eq!(state(&new), nickname::User::Registered);
    assert!(find(&bob, "ann").unwrap().chat == Some(queue));

    // The same key is good again, also after what has changed since.
    new.messenger.take_nickname(&global, &name("anna")).unwrap();
    told(&new);
    let again = User::on(&global);
    again.messenger.recover(&key).unwrap();
    told(&again);
    assert_eq!(find(&bob, "anna").unwrap().id.identity, person);
}

#[test]
fn a_key_works_only_while_it_is_the_last() {
    let (runtime, global) = start_global_relay();
    let folder = tempfile::tempdir().unwrap();
    let ann = register(&folder.path().join("ann.db"), &global, "ann");
    let unknown = |key: &RecoveryKey| {
        let user = User::on(&global);
        let result = user.messenger.recover(key);
        let unknown = tacita_core::Error::UnknownRecovery;
        assert!(matches!(result, Err(Error::Core(error)) if error == unknown));
        assert_eq!(state(&user), nickname::User::Missing);
    };
    let first = ann.messenger.create_recovery().unwrap();
    let second = ann.messenger.create_recovery().unwrap();
    told(&ann);
    unknown(&first);
    // Nothing remains of whoever deletes their user.
    ann.messenger.drop_nickname().unwrap();
    told(&ann);
    unknown(&second);

    ann.messenger.take_nickname(&global, &name("ann")).unwrap();
    let third = ann.messenger.create_recovery().unwrap();
    drop(runtime);
    // Without the relay nothing changes.
    assert!(ann.messenger.create_recovery().is_err());
    let ready = ann.messenger.with_client(Client::recovery).unwrap();
    assert_eq!(ready, Recovery::Ready);
    let user = User::on(&global);
    assert!(user.messenger.recover(&third).is_err());
    assert_eq!(state(&user), nickname::User::Missing);
}

/// Whoever is refused a nickname has nothing here that prevents them from coming back.
#[test]
fn one_can_first_try_to_register() {
    let (_runtime, global) = start_global_relay();
    let folder = tempfile::tempdir().unwrap();
    let ann = register(&folder.path().join("ann.db"), &global, "ann");
    let key = ann.messenger.create_recovery().unwrap();
    let new = User::on(&global);
    let taken = new.messenger.take_nickname(&global, &name("ann"));
    assert!(taken.is_err());
    new.messenger.recover(&key).unwrap();
    assert_eq!(state(&new), nickname::User::Registered);
}

#[test]
fn the_global_relay_must_answer_to_be_chosen() {
    let (runtime, relay) = start_relay("127.0.0.1:0", &RelayKey::generate().unwrap());
    let user = User::new();
    user.messenger.set_global(Some(&relay)).unwrap();
    assert_eq!(state(&user), nickname::User::Missing);
    user.messenger.set_global(None).unwrap();
    assert_eq!(state(&user), nickname::User::Unneeded);
    drop(runtime);
    assert!(user.messenger.set_global(Some(&relay)).is_err());
    assert_eq!(state(&user), nickname::User::Unneeded);
}

/// Nobody has lost anything here, so no chat ends.
#[test]
fn two_people_can_ask_each_other() {
    let (_runtime, relay) = start_relay("127.0.0.1:0", &RelayKey::generate().unwrap());
    let users = [User::new(), User::new()];
    let publish = |user: &User| user.messenger.with_client(|client| client.publish(&relay));
    let ids = [publish(&users[0]).unwrap(), publish(&users[1]).unwrap()];
    for (user, id) in [(&users[0], &ids[1]), (&users[1], &ids[0])] {
        user.messenger.request(id, &relay, "", "hi").unwrap();
    }
    for user in &users {
        user.wait_until(|user| !strangers(user).is_empty());
    }
    // They are told apart by the second in which they happen.
    std::thread::sleep(std::time::Duration::from_millis(1100));
    for (user, open) in [(&users[0], 1), (&users[1], 2)] {
        let number = strangers(user)[0].number;
        user.messenger.accept_stranger(number).unwrap();
        for user in &users {
            let connected = |chat: &&Chat| chat.connected && !chat.closed;
            user.wait_until(|user| user.chats().iter().filter(connected).count() == open);
        }
    }
}

/// The groups do not come back by themselves: an administrator lets the person in again.
#[test]
fn a_group_can_take_the_person_back() {
    let (_runtime, global) = start_global_relay();
    let folder = tempfile::tempdir().unwrap();
    let ann = register(&folder.path().join("ann.db"), &global, "ann");
    let bob = User::on(&global);
    bob.messenger.take_nickname(&global, &name("bob")).unwrap();
    connect(&global, &bob, &ann);
    let group = bob.messenger.create_group(&global, "Sea", "Bob").unwrap();
    let id = |bob: &User| {
        let mut chats = bob.chats().into_iter();
        let chat = chats.find(|chat| chat.queue == group);
        chat.unwrap().conversation.unwrap()
    };
    let id = id(&bob);
    let enter = |user: &User| {
        let chat = open_chats(&bob).remove(0).conversation.unwrap();
        bob.messenger.invite_to_group(group, &chat).unwrap();
        let can_join = |client: &mut Client| client.can_join(&id);
        user.wait_until(|user| user.messenger.with_client(can_join).unwrap());
        user.messenger.join_group(&id, "Ann").unwrap();
        user.wait_until(|user| user.messenger.send(&id, "here I am").is_ok());
        bob.wait_until(|bob| {
            let history = |client: &mut Client| client.history(&id, 1);
            let last = bob.messenger.with_client(history).unwrap().pop();
            last.is_some_and(|it| it.content == Content::Text("here I am".into()))
        });
    };
    enter(&ann);
    let key = ann.messenger.create_recovery().unwrap();
    drop(ann);

    let new = User::on(&global);
    new.messenger.recover(&key).unwrap();
    told(&new);
    let found = find(&new, "bob").unwrap();
    new.messenger
        .request(&found.id, &global, "Ann", "again")
        .unwrap();
    bob.wait(|update| matches!(update, Update::Received(Event::Request)).then_some(()));
    let stranger = bob
        .messenger
        .with_client(Client::strangers)
        .unwrap()
        .remove(0);
    bob.messenger.accept_stranger(stranger.number).unwrap();
    new.wait_until(|new| open_chats(new)[0].connected);
    let remove = GroupChange::Remove(stranger.identity);
    bob.messenger.change_group(group, &remove).unwrap();
    bob.wait_until(|bob| {
        let people = bob.messenger.with_client(|client| client.group(group));
        people.unwrap().people.iter().filter(|it| it.member).count() == 1
    });
    enter(&new);
}
