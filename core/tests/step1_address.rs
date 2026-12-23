use tacita_core::Error;
use tacita_core::address::{QueueAddress, QueueId};

const VALID: &str = "tacita://relay.example/q/00112233445566778899aabbccddeeff";

#[test]
fn random_ids_differ() {
    assert_ne!(QueueId::random().unwrap(), QueueId::random().unwrap());
}

#[test]
fn parses_and_prints_the_same_text() {
    let address: QueueAddress = VALID.parse().unwrap();
    assert_eq!(address.relay(), "relay.example");
    assert_eq!(address.to_string(), VALID);
}

#[test]
fn a_new_address_survives_a_round_trip() {
    for relay in ["relay.example", "localhost:8080", "a-b.example"] {
        let address = QueueAddress::new(relay, QueueId::random().unwrap()).unwrap();
        assert_eq!(address.to_string().parse(), Ok(address));
    }
}

#[test]
fn rejects_bad_relays() {
    let queue = QueueId::random().unwrap();
    for relay in [
        "",
        " ",
        "Relay.example",
        "relay.example/",
        "user@relay.example",
        "relay example",
        "relay.example?x",
        "relay.example:",
        "relay.example:port",
        "relay.example:99999",
        ":8080",
        "rélay.example",
    ] {
        assert_eq!(
            QueueAddress::new(relay, queue),
            Err(Error::InvalidAddress),
            "{relay:?}"
        );
    }
}

#[test]
fn rejects_malformed_addresses() {
    for text in [
        "",
        "tacita://",
        "https://relay.example/q/00112233445566778899aabbccddeeff",
        "tacita:///q/00112233445566778899aabbccddeeff",
        "tacita://relay.example/00112233445566778899aabbccddeeff",
        // Too short, too long, not hexadecimal, uppercase.
        "tacita://relay.example/q/00112233445566778899aabbccddee",
        "tacita://relay.example/q/00112233445566778899aabbccddeeff00",
        "tacita://relay.example/q/zz112233445566778899aabbccddeeff",
        "tacita://relay.example/q/00112233445566778899AABBCCDDEEFF",
        "tacita://relay.example/q/+0112233445566778899aabbccddeeff",
        "tacita://relay.example/q/00112233445566778899aabbccddeeff/",
        // 32 bytes, but slicing it every two bytes would split a character.
        "tacita://relay.example/q/0é112233445566778899aabbccddeef",
    ] {
        assert_eq!(
            text.parse::<QueueAddress>(),
            Err(Error::InvalidAddress),
            "{text:?}"
        );
    }
}
