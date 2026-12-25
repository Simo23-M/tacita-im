use tacita_core::delivery::{EnvelopeId, Inbox, Outbox};
use tacita_core::mailbox::{Destination, Mailbox};

fn mailbox() -> (Mailbox, Destination) {
    let mailbox = Mailbox::new("relay.example").unwrap();
    let destination = mailbox.destination().unwrap();
    (mailbox, destination)
}

/// What the owner of the mailbox would read.
fn messages(outbox: &Outbox, mailbox: &Mailbox) -> Vec<Vec<u8>> {
    let pending = outbox.pending();
    pending.map(|e| mailbox.open(&e.payload).unwrap()).collect()
}

#[test]
fn keeps_envelopes_in_order() {
    let mut outbox = Outbox::new();
    let (mailbox, to) = mailbox();
    let id = outbox.push(&to, b"one").unwrap();
    outbox.push(&to, b"two").unwrap();

    assert_eq!(messages(&outbox, &mailbox), [b"one", b"two"]);
    let first = outbox.pending().next().unwrap();
    assert_eq!((first.id, &first.to), (id, mailbox.address()));
}

#[test]
fn an_unconfirmed_envelope_is_sent_again() {
    let (_, to) = mailbox();
    let mut outbox = Outbox::new();
    outbox.push(&to, b"one").unwrap();

    let first: Vec<_> = outbox.pending().cloned().collect();
    let second: Vec<_> = outbox.pending().cloned().collect();
    assert_eq!(first, second);
    assert_eq!(first.len(), 1);
}

#[test]
fn confirmations_may_arrive_out_of_order_and_twice() {
    let (mailbox, to) = mailbox();
    let mut outbox = Outbox::new();
    outbox.push(&to, b"one").unwrap();
    let two = outbox.push(&to, b"two").unwrap();
    outbox.push(&to, b"three").unwrap();

    assert!(outbox.confirm(two));
    assert!(!outbox.confirm(two));
    assert_eq!(messages(&outbox, &mailbox), [&b"one"[..], b"three"]);
}

#[test]
fn equal_payloads_get_different_ids() {
    let mut outbox = Outbox::new();
    let (_, to) = mailbox();
    let a = outbox.push(&to, b"ok").unwrap();
    let b = outbox.push(&to, b"ok").unwrap();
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
