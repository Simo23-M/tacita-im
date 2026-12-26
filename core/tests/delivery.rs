mod common;

use common::relay;
use tacita_core::delivery::{EnvelopeId, Inbox, Outbox};
use tacita_core::mailbox::{Destination, Mailbox};
use tacita_core::store::{Store, Transaction};

fn with_db(work: impl FnOnce(&Transaction)) {
    let mut store = Store::in_memory().unwrap();
    store
        .transaction(|db| {
            work(db);
            Ok(())
        })
        .unwrap();
}

fn mailbox() -> (Mailbox, Destination) {
    let mailbox = Mailbox::new(&relay("relay.example")).unwrap();
    let destination = mailbox.destination().unwrap();
    (mailbox, destination)
}

/// Sends and confirms everything, and returns what the recipient would read.
fn drain(outbox: &Outbox, mailbox: &Mailbox) -> Vec<Vec<u8>> {
    std::iter::from_fn(|| {
        let envelope = outbox.oldest(&[]).unwrap()?;
        assert_eq!(&envelope.to, mailbox.address());
        assert!(outbox.confirm(envelope.id).unwrap());
        Some(mailbox.open(&envelope.payload).unwrap())
    })
    .collect()
}

#[test]
fn keeps_envelopes_in_order() {
    with_db(|db| {
        let outbox = Outbox::new(db);
        let (mailbox, to) = mailbox();
        let id = outbox.push(&to, b"one").unwrap();
        outbox.push(&to, b"two").unwrap();

        assert_eq!(outbox.oldest(&[]).unwrap().unwrap().id, id);
        assert_eq!(outbox.count(), Ok(2));
        assert_eq!(drain(&outbox, &mailbox), [b"one", b"two"]);
        assert_eq!(outbox.count(), Ok(0));
    });
}

#[test]
fn one_blocked_address_does_not_hold_up_the_others() {
    with_db(|db| {
        let outbox = Outbox::new(db);
        let ((_, blocked), (_, other)) = (mailbox(), mailbox());
        outbox.push(&blocked, b"one").unwrap();
        outbox.push(&blocked, b"two").unwrap();
        let id = outbox.push(&other, b"three").unwrap();

        let skip = [blocked.address().clone()];
        assert_eq!(outbox.oldest(&skip).unwrap().unwrap().id, id);
        let skip = [skip[0].clone(), other.address().clone()];
        assert_eq!(outbox.oldest(&skip), Ok(None));
    });
}

#[test]
fn an_unconfirmed_envelope_is_sent_again() {
    with_db(|db| {
        let (_, to) = mailbox();
        let outbox = Outbox::new(db);
        outbox.push(&to, b"one").unwrap();
        let first = outbox.oldest(&[]).unwrap();
        assert!(first.is_some());
        assert_eq!(outbox.oldest(&[]).unwrap(), first);
    });
}

#[test]
fn confirmations_may_arrive_out_of_order_and_twice() {
    with_db(|db| {
        let (mailbox, to) = mailbox();
        let outbox = Outbox::new(db);
        outbox.push(&to, b"one").unwrap();
        let two = outbox.push(&to, b"two").unwrap();
        outbox.push(&to, b"three").unwrap();

        assert_eq!(outbox.confirm(two), Ok(true));
        assert_eq!(outbox.confirm(two), Ok(false));
        assert_eq!(drain(&outbox, &mailbox), [&b"one"[..], b"three"]);
    });
}

#[test]
fn equal_payloads_get_different_ids() {
    with_db(|db| {
        let outbox = Outbox::new(db);
        let (_, to) = mailbox();
        let a = outbox.push(&to, b"ok").unwrap();
        let b = outbox.push(&to, b"ok").unwrap();
        assert_ne!(a, b);
    });
}

#[test]
fn the_inbox_recognises_repeats() {
    with_db(|db| {
        let inbox = Inbox::new(db);
        let id = EnvelopeId::random().unwrap();

        // Asking is not enough: the message has not been processed yet.
        assert_eq!(inbox.is_duplicate(id), Ok(false));
        assert_eq!(inbox.is_duplicate(id), Ok(false));

        inbox.mark_processed(id).unwrap();
        assert_eq!(inbox.is_duplicate(id), Ok(true));
        let other = EnvelopeId::random().unwrap();
        assert_eq!(inbox.is_duplicate(other), Ok(false));
    });
}
