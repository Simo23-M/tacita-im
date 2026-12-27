mod common;

use std::collections::HashSet;

use common::{TestDevice, relay};
use tacita_core::Error;

use tacita_core::mailbox::{BLOCK, Destination, Mailbox};

fn mailbox() -> (Mailbox, Destination) {
    let mailbox = Mailbox::new(&relay("relay.example")).unwrap();
    let destination = mailbox.destination().unwrap();
    (mailbox, destination)
}

#[test]
fn only_the_owner_can_open() {
    let (alice, to_alice) = mailbox();
    let (bob, _) = mailbox();
    let sealed = to_alice.seal(b"hello").unwrap();
    assert_eq!(alice.open(&sealed).unwrap(), b"hello");
    assert_eq!(bob.open(&sealed), Err(Error::Rejected));
}

#[test]
fn a_destination_travels_as_text() {
    let (alice, to_alice) = mailbox();
    let copy: Destination = to_alice.to_string().parse().unwrap();
    assert_eq!(copy, to_alice);
    assert_eq!(copy.address(), alice.address());
    assert_eq!(alice.open(&copy.seal(b"hello").unwrap()).unwrap(), b"hello");

    let text = to_alice.to_string();
    for bad in [&text[..text.len() - 2], &format!("{text}00"), "", "#"] {
        assert!(bad.parse::<Destination>().is_err(), "{bad:?}");
    }
    assert_eq!(format!("{to_alice:?}"), "Destination(..)");
}

#[test]
fn altered_or_foreign_data_is_refused() {
    let (alice, to_alice) = mailbox();
    let sealed = to_alice.seal(b"hello").unwrap();
    for index in 0..sealed.len() {
        let mut bad = sealed.clone();
        bad[index] ^= 1;
        let expected = if index == 0 {
            Error::Unsupported
        } else {
            Error::Rejected
        };
        assert_eq!(alice.open(&bad), Err(expected), "byte {index}");
    }
    assert_eq!(alice.open(b""), Err(Error::Malformed));
    assert_eq!(alice.open(&sealed[..20]), Err(Error::Malformed));
    assert_eq!(alice.open(&sealed[..33]), Err(Error::Rejected));
    assert_eq!(
        alice.open(&[sealed, vec![0]].concat()),
        Err(Error::Rejected)
    );
}

/// Every run of 8 bytes in the data.
fn windows(data: &[u8]) -> HashSet<&[u8]> {
    data.windows(8).collect()
}

#[test]
fn the_relay_cannot_link_the_two_directions_or_tell_messages_apart() {
    let (mut alice, mut bob) = (TestDevice::new().unwrap(), TestDevice::new().unwrap());
    let (_, to_alice) = mailbox();
    let (_, to_bob) = mailbox();
    let key_package = alice.key_package().unwrap();
    let (id, welcome) = bob
        .start_conversation(&alice.identity(), &key_package)
        .unwrap();
    alice.join(&welcome).unwrap();
    let from_bob = bob.encrypt(&id, b"ciao").unwrap();
    // With a renewal of her keys, which must not show either.
    let from_alice = alice.encrypt(&id, &[b'x'; 350]).unwrap();

    // The problem: MLS alone repeats the group id in both directions.
    assert!(!windows(&from_bob).is_disjoint(&windows(&from_alice)));

    let sealed = [
        to_alice.seal(&welcome).unwrap(),
        to_alice.seal(&from_bob).unwrap(),
        to_bob.seal(&from_alice).unwrap(),
        // Even the same message, sealed again.
        to_bob.seal(&from_alice).unwrap(),
    ];
    for (index, one) in sealed.iter().enumerate() {
        assert_eq!(one.len(), sealed[0].len());
        for other in &sealed[index + 1..] {
            assert!(windows(one).is_disjoint(&windows(other)));
        }
    }
    assert_eq!(sealed[0].len(), 1 + 32 + BLOCK + 16);
}
