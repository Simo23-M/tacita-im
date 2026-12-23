use tacita_core::address::{QueueAddress, QueueId};
use tacita_core::delivery::{EnvelopeId, Inbox, Outbox};

fn address() -> QueueAddress {
    QueueAddress::new("relay.example", QueueId::random().unwrap()).unwrap()
}

fn payloads(outbox: &Outbox) -> Vec<&[u8]> {
    outbox.pending().map(|e| e.payload.as_slice()).collect()
}

#[test]
fn keeps_envelopes_in_order() {
    let mut outbox = Outbox::new();
    let to = address();
    let id = outbox.push(to.clone(), b"one".to_vec()).unwrap();
    outbox.push(to.clone(), b"two".to_vec()).unwrap();

    assert_eq!(payloads(&outbox), [b"one", b"two"]);
    let first = outbox.pending().next().unwrap();
    assert_eq!((first.id, &first.to), (id, &to));
}

#[test]
fn an_unconfirmed_envelope_is_sent_again() {
    let mut outbox = Outbox::new();
    outbox.push(address(), b"one".to_vec()).unwrap();

    let first: Vec<_> = outbox.pending().cloned().collect();
    let second: Vec<_> = outbox.pending().cloned().collect();
    assert_eq!(first, second);
    assert_eq!(first.len(), 1);
}

#[test]
fn confirmations_may_arrive_out_of_order_and_twice() {
    let mut outbox = Outbox::new();
    outbox.push(address(), b"one".to_vec()).unwrap();
    let two = outbox.push(address(), b"two".to_vec()).unwrap();
    outbox.push(address(), b"three".to_vec()).unwrap();

    assert!(outbox.confirm(two));
    assert!(!outbox.confirm(two));
    assert_eq!(payloads(&outbox), [b"one".as_slice(), b"three"]);
}

#[test]
fn equal_payloads_get_different_ids() {
    let mut outbox = Outbox::new();
    let to = address();
    let a = outbox.push(to.clone(), b"ok".to_vec()).unwrap();
    let b = outbox.push(to, b"ok".to_vec()).unwrap();
    assert_ne!(a, b);
}

#[test]
fn the_inbox_recognises_repeats() {
    let mut inbox = Inbox::new();
    let id = EnvelopeId::random().unwrap();

    // Asking is not enough: the message has not been processed yet.
    assert!(!inbox.is_duplicate(id));
    assert!(!inbox.is_duplicate(id));

    inbox.mark_processed(id);
    assert!(inbox.is_duplicate(id));
    assert!(!inbox.is_duplicate(EnvelopeId::random().unwrap()));
}
