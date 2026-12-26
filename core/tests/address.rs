use tacita_core::Error;
use tacita_core::address::{QueueAddress, QueueId, RelayAddress};

const VALID: &str = "tacita://0101010101010101010101010101010101010101010101010101010101010101@relay.example/q/00112233445566778899aabbccddeeff";

#[test]
fn random_ids_differ() {
    assert_ne!(QueueId::random().unwrap(), QueueId::random().unwrap());
}

#[test]
fn parses_and_prints_the_same_text() {
    let address: QueueAddress = VALID.parse().unwrap();
    assert_eq!(address.relay().host(), "relay.example");
    assert_eq!(address.relay().key(), &[1; 32]);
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
        let address = RelayAddress::new([1; 32], relay).unwrap();
        assert_eq!(address.to_string().parse(), Ok(address.clone()));
        let address = QueueAddress::new(address, QueueId::random().unwrap());
        assert_eq!(address.to_string().parse(), Ok(address));
    }
}

#[test]
fn rejects_bad_relays() {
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
            RelayAddress::new([1; 32], relay),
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
        // No key, short, long, uppercase, or two of them.
        "tacita://relay.example/q/00112233445566778899aabbccddeeff",
        "tacita://@relay.example/q/00112233445566778899aabbccddeeff",
        "tacita://KEY00@relay.example/q/00112233445566778899aabbccddeeff",
        "tacita://00KEY@relay.example/q/00112233445566778899aabbccddeeff",
        "tacita://ABKEY@relay.example/q/00112233445566778899aabbccddeeff",
        "tacita://KEY@KEY@relay.example/q/00112233445566778899aabbccddeeff",
        "https://KEY@relay.example/q/00112233445566778899aabbccddeeff",
        "tacita://KEY@/q/00112233445566778899aabbccddeeff",
        "tacita://KEY@relay.example/00112233445566778899aabbccddeeff",
        // Too short, too long, not hexadecimal, uppercase.
        "tacita://KEY@relay.example/q/00112233445566778899aabbccddee",
        "tacita://KEY@relay.example/q/00112233445566778899aabbccddeeff00",
        "tacita://KEY@relay.example/q/zz112233445566778899aabbccddeeff",
        "tacita://KEY@relay.example/q/00112233445566778899AABBCCDDEEFF",
        "tacita://KEY@relay.example/q/+0112233445566778899aabbccddeeff",
        "tacita://KEY@relay.example/q/00112233445566778899aabbccddeeff/",
        // 32 bytes, but slicing it every two bytes would split a character.
        "tacita://KEY@relay.example/q/0é112233445566778899aabbccddeef",
    ] {
        // 31 bytes in the uppercase case, so that only the case is wrong.
        let text = &text
            .replace("ABKEY", &format!("AB{}", "01".repeat(31)))
            .replace("KEY", &"01".repeat(32));
        assert_eq!(
            text.parse::<QueueAddress>(),
            Err(Error::InvalidAddress),
            "{text:?}"
        );
    }
}

#[test]
fn enforces_the_dns_length_limits() {
    let accepts = |relay: &str| RelayAddress::new([1; 32], relay).is_ok();
    let label = "a".repeat(63);
    assert!(accepts(&label));
    assert!(!accepts(&"a".repeat(64)));

    let longest = format!("{label}.{label}.{label}.{}", "a".repeat(61));
    assert_eq!(longest.len(), 253);
    assert!(accepts(&longest));
    assert!(!accepts(&format!("{longest}a")));
}
