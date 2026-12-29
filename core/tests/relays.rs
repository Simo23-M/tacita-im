//! The relays to propose for new chats.

mod common;

use common::relay;
use tacita_core::client::Client;
use tacita_core::store::Store;

fn client() -> Client {
    Client::open(Store::in_memory().unwrap()).unwrap()
}

/// Host and number of chats of each, in order.
fn known(client: &mut Client) -> Vec<(String, u32)> {
    let relays = client.relays().unwrap().into_iter();
    let relays = relays.map(|known| (known.address.host().to_owned(), known.chats));
    relays.collect()
}

#[test]
fn what_is_used_is_proposed_again() {
    let (mut ann, mut bob) = (client(), client());
    assert!(known(&mut ann).is_empty());
    ann.invite(&relay("one.example")).unwrap();
    let invite = ann.invite(&relay("one.example")).unwrap();
    // A public id is not a chat.
    ann.publish(&relay("two.example")).unwrap();
    assert_eq!(
        known(&mut ann),
        [("one.example".into(), 2), ("two.example".into(), 0)]
    );
    bob.accept(&invite, &relay("one.example")).unwrap();
    assert_eq!(known(&mut bob), [("one.example".into(), 1)]);
}

#[test]
fn the_owner_decides_which_come_and_in_which_order() {
    let mut ann = client();
    for host in ["one.example", "two.example", "three.example", "one.example"] {
        ann.add_relay(&relay(host)).unwrap();
    }
    let hosts = |ann: &mut Client| -> Vec<String> {
        known(ann).into_iter().map(|(host, _)| host).collect()
    };
    assert_eq!(
        hosts(&mut ann),
        ["one.example", "two.example", "three.example"]
    );
    ann.prefer_relay(&relay("three.example")).unwrap();
    assert_eq!(
        hosts(&mut ann),
        ["three.example", "one.example", "two.example"]
    );
    // There is only one first, and nothing changes for one that is not known.
    ann.prefer_relay(&relay("two.example")).unwrap();
    ann.prefer_relay(&relay("other.example")).unwrap();
    assert_eq!(
        hosts(&mut ann),
        ["two.example", "one.example", "three.example"]
    );
    ann.remove_relay(&relay("two.example")).unwrap();
    assert_eq!(hosts(&mut ann), ["one.example", "three.example"]);
}

#[test]
fn a_relay_that_was_removed_comes_back_only_if_asked() {
    let mut ann = client();
    ann.invite(&relay("one.example")).unwrap();
    ann.remove_relay(&relay("one.example")).unwrap();
    ann.prefer_relay(&relay("one.example")).unwrap();
    ann.invite(&relay("one.example")).unwrap();
    assert!(known(&mut ann).is_empty());
    // The chats there go on.
    assert_eq!(ann.mailboxes().unwrap().len(), 2);
    ann.add_relay(&relay("one.example")).unwrap();
    assert_eq!(known(&mut ann), [("one.example".into(), 2)]);
}
