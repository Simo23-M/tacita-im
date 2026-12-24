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
    for relay in [
        "relay.example",
        "localhost:8080",
        "a-b.example",
        "192.168.1.10:8080",
    ] {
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
        "relay.example:0",
        "relay.example:080",
        "relay.example:+80",
        "relay..example",
        ".example",
        "-a.example",
        "a-.example",
        "[::1]:8080",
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

#[test]
fn enforces_the_dns_length_limits() {
    let queue = QueueId::random().unwrap();
    let accepts = |relay: &str| QueueAddress::new(relay, queue).is_ok();
    let label = "a".repeat(63);
    assert!(accepts(&label));
    assert!(!accepts(&"a".repeat(64)));

    let longest = format!("{label}.{label}.{label}.{}", "a".repeat(61));
    assert_eq!(longest.len(), 253);
    assert!(accepts(&longest));
    assert!(!accepts(&format!("{longest}a")));
}
