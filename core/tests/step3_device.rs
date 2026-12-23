use tacita_core::Error;
use tacita_core::device::{ConversationId, Device};

/// Alice has scanned Bob's QR code and started a conversation he joined.
fn connected() -> (Device, Device, ConversationId) {
    let mut alice = Device::new().unwrap();
    let mut bob = Device::new().unwrap();
    let key_package = bob.key_package().unwrap();
    let (id, welcome) = alice
        .start_conversation(&bob.identity(), &key_package)
        .unwrap();
    assert_eq!(bob.join(&welcome).unwrap(), id);
    (alice, bob, id)
}

#[test]
fn messages_travel_both_ways() {
    let (mut alice, mut bob, id) = connected();
    let wire = alice.encrypt(&id, "ciao 🤫".as_bytes()).unwrap();
    assert_eq!(bob.decrypt(&id, &wire).unwrap(), "ciao 🤫".as_bytes());
    let wire = bob.encrypt(&id, b"").unwrap();
    assert_eq!(alice.decrypt(&id, &wire).unwrap(), b"");
}

#[test]
fn each_side_knows_who_the_other_is() {
    let (alice, bob, id) = connected();
    assert_ne!(alice.identity(), bob.identity());
    assert_eq!(alice.peer(&id).unwrap(), bob.identity());
    assert_eq!(bob.peer(&id).unwrap(), alice.identity());
}

#[test]
fn a_server_cannot_substitute_a_key_package() {
    let mut alice = Device::new().unwrap();
    let bob = Device::new().unwrap();
    let mut mallory = Device::new().unwrap();
    let substituted = mallory.key_package().unwrap();
    assert_eq!(
        alice.start_conversation(&bob.identity(), &substituted),
        Err(Error::WrongIdentity)
    );
}

#[test]
fn an_altered_key_package_is_rejected() {
    let mut alice = Device::new().unwrap();
    let mut bob = Device::new().unwrap();
    let mut key_package = bob.key_package().unwrap();
    *key_package.last_mut().unwrap() ^= 1;
    assert_eq!(
        alice.start_conversation(&bob.identity(), &key_package),
        Err(Error::Rejected)
    );
}

#[test]
fn a_welcome_works_once_and_only_for_its_recipient() {
    let mut alice = Device::new().unwrap();
    let mut bob = Device::new().unwrap();
    let key_package = bob.key_package().unwrap();
    let (_, welcome) = alice
        .start_conversation(&bob.identity(), &key_package)
        .unwrap();

    let mut eve = Device::new().unwrap();
    assert_eq!(eve.join(&welcome), Err(Error::Rejected));
    bob.join(&welcome).unwrap();
    assert_eq!(bob.join(&welcome), Err(Error::Rejected));
}

#[test]
fn altered_and_repeated_messages_are_rejected() {
    let (mut alice, mut bob, id) = connected();
    let wire = alice.encrypt(&id, b"hello").unwrap();

    let mut altered = wire.clone();
    *altered.last_mut().unwrap() ^= 1;
    assert_eq!(bob.decrypt(&id, &altered), Err(Error::Rejected));

    // The failed attempt must not prevent the real message from being read.
    assert_eq!(bob.decrypt(&id, &wire).unwrap(), b"hello");
    assert_eq!(bob.decrypt(&id, &wire), Err(Error::Rejected));
}

#[test]
fn messages_may_arrive_out_of_order() {
    let (mut alice, mut bob, id) = connected();
    let one = alice.encrypt(&id, b"one").unwrap();
    let two = alice.encrypt(&id, b"two").unwrap();
    assert_eq!(bob.decrypt(&id, &two).unwrap(), b"two");
    assert_eq!(bob.decrypt(&id, &one).unwrap(), b"one");
}

#[test]
fn padding_hides_short_lengths_on_both_sides() {
    let (mut alice, mut bob, id) = connected();
    for device in [&mut alice, &mut bob] {
        let short = device.encrypt(&id, b"a").unwrap();
        let longer = device.encrypt(&id, &[b'a'; 100]).unwrap();
        assert_eq!(short.len(), longer.len());
    }
}

#[test]
fn conversations_are_separate() {
    let (mut alice, mut bob, first) = connected();
    let key_package = bob.key_package().unwrap();
    let (second, welcome) = alice
        .start_conversation(&bob.identity(), &key_package)
        .unwrap();
    bob.join(&welcome).unwrap();
    assert_ne!(first, second);

    let wire = alice.encrypt(&first, b"hello").unwrap();
    assert_eq!(bob.decrypt(&second, &wire), Err(Error::Rejected));
    assert_eq!(bob.decrypt(&first, &wire).unwrap(), b"hello");
}

#[test]
fn unknown_conversations_are_reported() {
    let (_, _, id) = connected();
    let mut stranger = Device::new().unwrap();
    assert_eq!(stranger.encrypt(&id, b"x"), Err(Error::UnknownConversation));
    assert_eq!(stranger.decrypt(&id, b"x"), Err(Error::UnknownConversation));
    assert_eq!(stranger.peer(&id), Err(Error::UnknownConversation));
}

#[test]
fn garbage_is_malformed_and_never_panics() {
    let (mut alice, mut bob, id) = connected();
    let wire = alice.encrypt(&id, b"hello").unwrap();

    for garbage in [&b""[..], b"\0", &[0xff; 64], &wire[..wire.len() / 2]] {
        assert_eq!(bob.decrypt(&id, garbage), Err(Error::Malformed));
        assert_eq!(bob.join(garbage), Err(Error::Malformed));
        assert_eq!(
            alice.start_conversation(&bob.identity(), garbage),
            Err(Error::Malformed)
        );
    }

    // Valid MLS data of the wrong kind is malformed too.
    let key_package = bob.key_package().unwrap();
    assert_eq!(bob.decrypt(&id, &key_package), Err(Error::Malformed));
    assert_eq!(bob.join(&wire), Err(Error::Malformed));
}
