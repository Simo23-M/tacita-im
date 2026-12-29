//! Finding people by their nickname, through real relays. See ADR 0040.

mod common;

use common::{User, link, link_new, start_global_relay, start_old_relay, start_relay};
use tacita_core::client::nickname::{self, Found, OwnNickname};
use tacita_core::client::{Client, Event};
use tacita_core::nickname::Nickname;
use tacita_net::messenger::{Error, Update};
use tacita_net::relay;
use tacita_relay::tls::RelayKey;

fn name(text: &str) -> Nickname {
    text.parse().unwrap()
}

fn own(user: &User) -> Option<OwnNickname> {
    user.messenger.with_client(Client::nickname).unwrap()
}

/// What the relays that answer say.
fn find(user: &User, text: &str) -> Vec<Found> {
    let answers = user.messenger.find(&name(text)).unwrap().into_iter();
    let found = answers.filter_map(|answer| answer.found.ok().flatten());
    found.collect()
}

fn nothing_to_do(user: &User) -> bool {
    let idle = |client: &mut Client| Ok(!client.has_nicknames()?);
    user.messenger.with_client(idle).unwrap()
}

#[test]
fn someone_is_found_on_all_the_relays_and_written_to() {
    let start = || start_relay("127.0.0.1:0", &RelayKey::generate().unwrap());
    let ((_one, here), (_two, there)) = (start(), start());
    let (_old, before) = start_old_relay("/n/");
    let (ann, other, bob) = (User::new(), User::new(), User::new());
    ann.messenger.take_nickname(&here, &name("ann")).unwrap();
    other.messenger.take_nickname(&there, &name("ann")).unwrap();
    for relay in [&here, &there, &before] {
        bob.messenger.add_relay(relay).unwrap();
    }

    // The same nickname can be of two people, each on their relay.
    let answers = bob.messenger.find(&name("ann")).unwrap();
    assert_eq!(answers.len(), 3);
    for answer in &answers {
        match &answer.found {
            Ok(Some(found)) => {
                assert!(!found.own && found.chat.is_none());
                assert_eq!(*found.id.destination.address().relay(), answer.relay);
            }
            Err(Error::Relay(relay::Error::TooOld)) => assert_eq!(answer.relay, before),
            _ => panic!("wrong answer"),
        }
    }
    assert!(find(&bob, "anna").is_empty());

    let id = &answers[0].found.as_ref().unwrap().as_ref().unwrap().id;
    let queue = bob.messenger.request(id, &here, "Bob", "hello").unwrap();
    ann.wait(|update| matches!(update, Update::Received(Event::Request)).then_some(()));
    let strangers = ann.messenger.with_client(Client::strangers).unwrap();
    assert_eq!(strangers[0].text, "hello");
    ann.messenger.accept_stranger(strangers[0].number).unwrap();
    bob.wait_until(|bob| bob.chats()[0].conversation.is_some());
    assert_eq!(find(&bob, "ann")[0].chat, Some(queue));
}

#[test]
fn a_nickname_is_of_one_person_until_they_leave_it() {
    let (_runtime, relay) = start_relay("127.0.0.1:0", &RelayKey::generate().unwrap());
    let (ann, bob) = (User::new(), User::new());
    ann.messenger.take_nickname(&relay, &name("ann")).unwrap();
    // It takes neither the nickname nor a public id.
    let taken = bob.messenger.take_nickname(&relay, &name("ann"));
    assert!(matches!(taken, Err(Error::Relay(relay::Error::Taken))));
    assert_eq!(own(&bob), None);
    let public = bob.messenger.with_client(Client::public_id).unwrap();
    assert!(public.is_none());

    ann.messenger.take_nickname(&relay, &name("anna")).unwrap();
    bob.wait_until(|bob| bob.messenger.take_nickname(&relay, &name("ann")).is_ok());
    ann.messenger.drop_nickname().unwrap();
    ann.wait_until(nothing_to_do);
    bob.messenger.take_nickname(&relay, &name("anna")).unwrap();
    assert_eq!(own(&bob).unwrap().name, name("anna"));
}

#[test]
fn a_new_public_id_takes_the_place_of_the_old_one() {
    let (_runtime, relay) = start_relay("127.0.0.1:0", &RelayKey::generate().unwrap());
    let (ann, bob) = (User::new(), User::new());
    bob.messenger.add_relay(&relay).unwrap();
    ann.messenger.take_nickname(&relay, &name("ann")).unwrap();
    let new = ann.messenger.publish(&relay).unwrap();
    bob.wait_until(|bob| find(bob, "ann")[0].id == new);
}

#[test]
fn all_the_devices_of_a_person_have_the_same_nickname() {
    let (_runtime, relay) = start_relay("127.0.0.1:0", &RelayKey::generate().unwrap());
    let (phone, bob) = (User::new(), User::new());
    bob.messenger.add_relay(&relay).unwrap();
    phone.messenger.take_nickname(&relay, &name("ann")).unwrap();
    let pc = link(&relay, &phone);
    pc.wait_until(|pc| own(pc).is_some());
    assert!(!own(&pc).unwrap().here && own(&phone).unwrap().here);
    let person = phone.messenger.with_client(Client::person).unwrap();
    assert_eq!(find(&bob, "ann")[0].id.identity, person);
    assert!(find(&pc, "ann")[0].own);

    // The computer takes the place of the phone.
    pc.messenger.take_nickname(&relay, &name("ann")).unwrap();
    phone.wait_until(|phone| !own(phone).unwrap().here);
    let holder = find(&bob, "ann").remove(0).id.identity;
    assert_ne!(holder, person);

    // Without the computer it comes back, and what the computer knows is of no use.
    phone.messenger.unlink(&holder).unwrap();
    phone.wait_until(|phone| own(phone).unwrap().here);
    bob.wait_until(|bob| find(bob, "ann")[0].id.identity == person);
    let stolen = pc.messenger.take_nickname(&relay, &name("ann"));
    assert!(stolen.is_err());
    assert_eq!(find(&bob, "ann")[0].id.identity, person);
}

/// See ADR 0041.
#[test]
fn everyone_registers_on_the_global_relay_and_is_found_there() {
    let (runtime, global) = start_global_relay();
    let (_other, elsewhere) = start_relay("127.0.0.1:0", &RelayKey::generate().unwrap());
    let registered = |user: &User| {
        let state = user.messenger.with_client(Client::user).unwrap();
        state == nickname::User::Registered
    };
    let (ann, bob) = (User::on(&global), User::on(&global));
    assert!(!registered(&ann));
    ann.messenger.take_nickname(&global, &name("ann")).unwrap();
    assert!(registered(&ann));
    // Whoever is refused is still nobody, and can choose again.
    let taken = bob.messenger.take_nickname(&global, &name("ann"));
    assert!(matches!(taken, Err(Error::Relay(relay::Error::Taken))));
    assert!(!registered(&bob));
    bob.messenger.take_nickname(&global, &name("bob")).unwrap();

    // The other relays are for chats: nobody is looked for there.
    bob.messenger.add_relay(&elsewhere).unwrap();
    let answers = bob.messenger.find(&name("ann")).unwrap();
    assert!(answers.len() == 1 && answers[0].relay == global);
    let found = answers[0].found.as_ref().unwrap().as_ref().unwrap();
    let written = bob.messenger.request(&found.id, &global, "Bob", "hello");
    written.unwrap();
    ann.wait(|update| matches!(update, Update::Received(Event::Request)).then_some(()));

    // Another device of the same person is not another user.
    let phone = User::on(&global);
    phone
        .messenger
        .take_nickname(&global, &name("cat"))
        .unwrap();
    let pc = link_new(&global, &phone, User::on(&global));
    pc.wait_until(|pc| own(pc).is_some());
    assert!(registered(&pc) && own(&pc).unwrap().name == name("cat"));

    // Without the relay nobody can register, and nothing changes.
    drop(runtime);
    let dan = User::on(&global);
    assert!(dan.messenger.take_nickname(&global, &name("dan")).is_err());
    assert!(!registered(&dan) && registered(&ann));
}
