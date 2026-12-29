//! The name and the picture with which every chat begins.

mod common;
#[path = "common/pair.rs"]
mod pair;

use common::relay;
use pair::{chat, client, connect, deliver};
use tacita_core::Error;
use tacita_core::client::{Client, Event};
use tacita_core::content::MAX_PICTURE;
use tacita_core::device::ConversationId;

const FACE: &[u8] = b"a face";

/// What `client` sees of the other side: name and picture.
fn sees(client: &mut Client, conversation: &ConversationId) -> (String, Option<Vec<u8>>) {
    let chat = chat(client, conversation);
    let picture = client.picture(conversation).unwrap();
    assert_eq!(chat.picture.is_some(), picture.is_some());
    (chat.peer_name, picture)
}

fn seen(name: &str, picture: Option<&[u8]>) -> (String, Option<Vec<u8>>) {
    (name.to_owned(), picture.map(<[u8]>::to_vec))
}

/// Accepts an invite of `host` with the name of the profile, as the app does.
fn meet(host: &mut Client, guest: &mut Client) -> ConversationId {
    let invite = host.invite(&relay("relay.example")).unwrap();
    let conversation = guest.accept(&invite, &relay("relay.example")).unwrap();
    for client in [&mut *guest, &mut *host] {
        let name = client.profile().unwrap().name;
        let queue = client.chats().unwrap().pop().unwrap().queue;
        client.introduce(queue, &name).unwrap();
    }
    deliver(guest, host);
    deliver(host, guest);
    conversation
}

#[test]
fn a_new_chat_begins_with_the_profile() {
    let (mut ann, mut bob) = (client(), client());
    ann.set_profile_name("  Ann\n").unwrap();
    ann.set_profile_picture(FACE).unwrap();
    assert_eq!(ann.profile().unwrap().name, "Ann");
    let first = meet(&mut ann, &mut bob);
    assert_eq!(sees(&mut bob, &first), seen("Ann", Some(FACE)));
    let second = meet(&mut bob, &mut ann);
    assert_eq!(sees(&mut bob, &second), seen("Ann", Some(FACE)));
    assert_eq!(sees(&mut ann, &first), seen("", None));
}

#[test]
fn a_change_reaches_the_chats_that_use_the_profile() {
    let (mut ann, mut bob) = (client(), client());
    let chat = connect(&mut ann, &mut bob);
    ann.set_profile_name("Ann").unwrap();
    ann.set_profile_picture(FACE).unwrap();
    let events = deliver(&mut ann, &mut bob);
    assert!(matches!(events[..], [Event::Named(_), Event::Named(_)]));
    assert_eq!(sees(&mut bob, &chat), seen("Ann", Some(FACE)));
    let before = self::chat(&mut bob, &chat).picture;

    ann.set_profile_picture(b"another").unwrap();
    ann.set_profile_name("Anna").unwrap();
    // The same again is not worth telling.
    ann.set_profile_picture(b"another").unwrap();
    ann.set_profile_name("Anna").unwrap();
    assert_eq!(deliver(&mut ann, &mut bob).len(), 2);
    assert_eq!(sees(&mut bob, &chat), seen("Anna", Some(b"another")));
    assert_ne!(self::chat(&mut bob, &chat).picture, before);

    ann.set_profile_picture(b"").unwrap();
    deliver(&mut ann, &mut bob);
    assert_eq!(sees(&mut bob, &chat), seen("Anna", None));
}

#[test]
fn without_a_name_there_is_no_picture() {
    let (mut ann, mut bob) = (client(), client());
    let chat = connect(&mut ann, &mut bob);
    ann.set_profile_picture(FACE).unwrap();
    assert!(deliver(&mut ann, &mut bob).is_empty());
    ann.set_profile_name("Ann").unwrap();
    deliver(&mut ann, &mut bob);
    assert_eq!(sees(&mut bob, &chat), seen("Ann", Some(FACE)));
    ann.set_profile_name("").unwrap();
    deliver(&mut ann, &mut bob);
    assert_eq!(sees(&mut bob, &chat), seen("", None));
    // It does not leave before the name for this chat has been chosen.
    let invite = bob.invite(&relay("relay.example")).unwrap();
    ann.accept(&invite, &relay("relay.example")).unwrap();
    let events = deliver(&mut ann, &mut bob);
    assert!(matches!(events[..], [Event::Connected(_)]));
}

#[test]
fn behind_another_name_there_is_no_picture() {
    let (mut ann, mut bob) = (client(), client());
    ann.set_profile_name("Ann").unwrap();
    ann.set_profile_picture(FACE).unwrap();
    let chat = meet(&mut ann, &mut bob);
    let queue = self::chat(&mut ann, &chat).queue;
    ann.introduce(queue, "Nightingale").unwrap();
    deliver(&mut ann, &mut bob);
    assert_eq!(sees(&mut bob, &chat), seen("Nightingale", None));

    // Nothing that changes in the profile can be connected to that name.
    ann.set_profile_picture(b"another").unwrap();
    ann.set_profile_name("Anna").unwrap();
    assert!(deliver(&mut ann, &mut bob).is_empty());
    ann.introduce(queue, "Anna").unwrap();
    deliver(&mut ann, &mut bob);
    assert_eq!(sees(&mut bob, &chat), seen("Anna", Some(b"another")));

    // Neither can what is chosen before they join.
    let invite = ann.invite(&relay("relay.example")).unwrap();
    let queue = invite.destination.address().queue();
    ann.introduce(queue, "Nobody").unwrap();
    let chat = bob.accept(&invite, &relay("relay.example")).unwrap();
    deliver(&mut bob, &mut ann);
    deliver(&mut ann, &mut bob);
    assert_eq!(sees(&mut bob, &chat), seen("Nobody", None));
}

#[test]
fn a_picture_too_large_for_an_envelope_is_refused() {
    let mut ann = client();
    let mut bob = client();
    let chat = connect(&mut ann, &mut bob);
    ann.set_profile_name("Ann").unwrap();
    deliver(&mut ann, &mut bob);
    let large = vec![7; MAX_PICTURE + 1];
    assert_eq!(ann.set_profile_picture(&large), Err(Error::TooLong));
    ann.set_profile_picture(&large[1..]).unwrap();
    let envelope = ann.next_to_send(&[]).unwrap().unwrap();
    assert!(envelope.payload.len() <= 64 * 1024); // the relay's limit
    deliver(&mut ann, &mut bob);
    assert_eq!(sees(&mut bob, &chat), seen("Ann", Some(&large[1..])));
}

#[test]
fn a_chat_that_is_closed_does_not_stop_the_others() {
    let (mut ann, mut bob, mut eve) = (client(), client(), client());
    let (gone, chat) = (connect(&mut ann, &mut eve), connect(&mut ann, &mut bob));
    let queue = self::chat(&mut eve, &gone).queue;
    eve.delete_chat(queue).unwrap();
    deliver(&mut eve, &mut ann);
    ann.set_profile_name("Ann").unwrap();
    ann.set_profile_picture(FACE).unwrap();
    deliver(&mut ann, &mut bob);
    assert_eq!(sees(&mut bob, &chat), seen("Ann", Some(FACE)));
}

#[test]
fn in_a_group_only_the_name_counts() {
    let (mut ann, mut bob) = (client(), client());
    connect(&mut ann, &mut bob);
    ann.set_profile_name("Ann").unwrap();
    ann.set_profile_picture(FACE).unwrap();
    let relay = relay("relay.example");
    let groups = ["Ann", "Nightingale", ""].map(|name| {
        let group = ann.create_group(&relay, "Gita", name).unwrap();
        (group, name)
    });
    for profile in ["Anna", "", "Ann"] {
        ann.set_profile_name(profile).unwrap();
        for (group, name) in &groups {
            // Once it has none, it stays so.
            let expected = match *name {
                "Ann" if profile == "Anna" => "Anna",
                "Ann" => "",
                name => name,
            };
            let mut chats = ann.chats().unwrap().into_iter();
            let chat = chats.find(|chat| chat.queue == *group).unwrap();
            assert_eq!((chat.own_name.as_str(), chat.picture), (expected, None));
        }
    }
}

#[test]
fn the_first_name_used_is_proposed_again() {
    let (mut ann, mut bob) = (client(), client());
    let chat = connect(&mut ann, &mut bob);
    let queue = self::chat(&mut ann, &chat).queue;
    ann.introduce(queue, "Ann").unwrap();
    assert_eq!(ann.profile().unwrap().name, "Ann");
    ann.introduce(queue, "Nightingale").unwrap();
    assert_eq!(ann.profile().unwrap().name, "Ann");
}
