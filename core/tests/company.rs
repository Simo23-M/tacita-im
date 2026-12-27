//! Companies: the badge and the limits of ADR 0023.

mod common;
#[path = "common/pair.rs"]
mod pair;

use common::relay;
use pair::{chat, client, connect, deliver};
use tacita_core::Error;
use tacita_core::client::company::MESSAGES_EACH;
use tacita_core::client::{Client, Event};
use tacita_core::device::ConversationId;
use tacita_core::domain::{Domain, record_value};

fn domain(name: &str) -> Domain {
    name.parse().unwrap()
}

/// What the DNS would say if `client` had published its identity under `name`.
fn proof(client: &mut Client, name: &str) -> Vec<u8> {
    let value = record_value(&client.identity().unwrap());
    format!("{} {value}", domain(name).record_name()).into_bytes()
}

fn become_company(client: &mut Client, name: &str) {
    let proof = proof(client, name);
    client.become_company(&domain(name), &proof).unwrap();
}

fn company(name: &str) -> Client {
    let mut client = client();
    become_company(&mut client, name);
    client
}

/// The domain on the badge of the other side.
fn badge(client: &mut Client, conversation: &ConversationId) -> Option<String> {
    let company = chat(client, conversation).company?;
    assert!(company.proven);
    Some(company.domain.to_string())
}

fn refused(events: &[Event], error: &Error) -> bool {
    matches!(events, [Event::Refused(refused)] if refused == error)
}

#[test]
fn the_badge_arrives_with_the_chat_whoever_invited() {
    let (mut shop, mut ann, mut bob) = (company("shop.example"), client(), client());
    let with_ann = connect(&mut shop, &mut ann);
    assert_eq!(badge(&mut ann, &with_ann), Some("shop.example".into()));
    let with_bob = connect(&mut bob, &mut shop);
    assert_eq!(badge(&mut bob, &with_bob), Some("shop.example".into()));
    // Nobody else gets one.
    assert_eq!(badge(&mut shop, &with_ann), None);
    assert_eq!(chat(&mut ann, &with_ann).left, None);
}

#[test]
fn a_domain_needs_the_proof_for_this_device() {
    let (mut shop, mut thief) = (client(), client());
    let stolen = proof(&mut shop, "shop.example");
    let shop_domain = domain("shop.example");
    let result = thief.become_company(&shop_domain, &stolen);
    assert_eq!(result, Err(Error::Rejected));
    let own = proof(&mut thief, "thief.example");
    let result = thief.become_company(&shop_domain, &own);
    assert_eq!(result, Err(Error::Rejected));
    assert_eq!(
        thief.become_company(&shop_domain, b"nonsense"),
        Err(Error::Malformed)
    );
    assert_eq!(thief.company(), Ok(None));
}

#[test]
fn a_company_cannot_write_first() {
    let (mut shop, mut ann) = (company("shop.example"), client());
    let conversation = connect(&mut shop, &mut ann);
    assert_eq!(chat(&mut shop, &conversation).left, Some(0));
    assert_eq!(shop.send(&conversation, "Sale!"), Err(Error::MustWait));
    assert!(
        shop.history(&conversation, 9).unwrap().is_empty() && shop.unsent().unwrap() == 0,
        "nothing remains of a message that cannot be sent"
    );

    ann.send(&conversation, "Are you open?").unwrap();
    deliver(&mut ann, &mut shop);
    for left in (0..MESSAGES_EACH).rev() {
        shop.send(&conversation, "Yes").unwrap();
        assert_eq!(chat(&mut shop, &conversation).left, Some(left));
    }
    assert_eq!(shop.send(&conversation, "Sale!"), Err(Error::MustWait));
    assert_eq!(
        deliver(&mut shop, &mut ann).len(),
        usize::try_from(MESSAGES_EACH).unwrap()
    );
    // The person has no limit.
    for _ in 0..MESSAGES_EACH * 3 {
        ann.send(&conversation, "Thanks").unwrap();
    }
}

#[test]
fn messages_that_cross_are_never_lost() {
    let (mut shop, mut ann) = (company("shop.example"), client());
    let conversation = connect(&mut shop, &mut ann);
    ann.send(&conversation, "one").unwrap();
    deliver(&mut ann, &mut shop);
    for round in 0..4 {
        // All that the shop may send leaves while Ann writes twice.
        while shop.send(&conversation, "reply").is_ok() {}
        ann.send(&conversation, "two").unwrap();
        ann.send(&conversation, "three").unwrap();
        let events = deliver(&mut shop, &mut ann);
        assert!(!events.is_empty(), "{round}");
        assert!(events.iter().all(|e| matches!(e, Event::Message(..))));
        deliver(&mut ann, &mut shop);
    }
}

#[test]
fn a_chat_that_becomes_a_company_keeps_its_limits() {
    let (mut shop, mut ann) = (client(), client());
    let conversation = connect(&mut shop, &mut ann);
    shop.send(&conversation, "hello").unwrap();
    deliver(&mut shop, &mut ann);
    become_company(&mut shop, "shop.example");
    assert_eq!(shop.send(&conversation, "Sale!"), Err(Error::MustWait));
    // No message, no traffic: Ann learns it with the next one.
    assert_eq!(shop.unsent(), Ok(0));
    assert_eq!(badge(&mut ann, &conversation), None);
    ann.send(&conversation, "hello").unwrap();
    deliver(&mut ann, &mut shop);
    shop.send(&conversation, "Welcome").unwrap();
    deliver(&mut shop, &mut ann);
    assert_eq!(badge(&mut ann, &conversation), Some("shop.example".into()));

    // It cannot escape them by going back, but new chats are those of a person.
    shop.leave_company().unwrap();
    assert_eq!(shop.company(), Ok(None));
    while shop.send(&conversation, "Sale!").is_ok() {}
    assert_eq!(chat(&mut shop, &conversation).left, Some(0));
    let mut bob = client();
    let with_bob = connect(&mut shop, &mut bob);
    assert_eq!(chat(&mut shop, &with_bob).left, None);
    assert_eq!(badge(&mut bob, &with_bob), None);
}

#[test]
fn a_new_domain_is_shown_from_the_next_message() {
    let (mut shop, mut ann) = (company("shop.example"), client());
    let conversation = connect(&mut shop, &mut ann);
    ann.send(&conversation, "hello").unwrap();
    deliver(&mut ann, &mut shop);
    shop.send(&conversation, "Welcome").unwrap();
    // The proof was sent on connecting, and is not repeated at every message.
    assert_eq!(deliver(&mut shop, &mut ann).len(), 1);
    become_company(&mut shop, "new.example");
    shop.send(&conversation, "We have moved").unwrap();
    assert_eq!(deliver(&mut shop, &mut ann).len(), 2);
    assert_eq!(badge(&mut ann, &conversation), Some("new.example".into()));
}

#[test]
fn companies_stay_out_of_groups() {
    let (mut shop, mut ann, mut bob) = (company("shop.example"), client(), client());
    let at = relay("relay.example");
    let created = shop.create_group(&at, "Customers", "Shop");
    assert!(created == Err(Error::NoCompanies));

    let with_shop = connect(&mut shop, &mut ann);
    let group = ann.create_group(&at, "Trip", "Ann").unwrap();
    assert_eq!(
        ann.invite_to_group(group, &with_shop),
        Err(Error::NoCompanies)
    );
    // Whoever is in a group cannot become one.
    let own = proof(&mut ann, "ann.example");
    assert_eq!(
        ann.become_company(&domain("ann.example"), &own),
        Err(Error::NoCompanies)
    );

    // An invite sent before is useless, on both sides.
    let with_bob = connect(&mut ann, &mut bob);
    ann.invite_to_group(group, &with_bob).unwrap();
    become_company(&mut bob, "bob.example");
    assert!(refused(&deliver(&mut ann, &mut bob), &Error::NoCompanies));
    let id = ann.chats().unwrap();
    let id = id.iter().find(|chat| chat.group.is_some()).unwrap();
    let id = id.conversation.clone().unwrap();
    assert!(bob.join_group(&id, "Bob") == Err(Error::NoCompanies));
}

#[test]
fn an_invite_to_a_group_from_a_company_is_refused() {
    let (mut shop, mut ann) = (client(), client());
    let conversation = connect(&mut shop, &mut ann);
    let group = shop
        .create_group(&relay("relay.example"), "Customers", "Shop")
        .unwrap();
    shop.invite_to_group(group, &conversation).unwrap();
    let invite = shop.next_to_send(&[]).unwrap().unwrap();
    shop.sent(invite.id).unwrap();
    shop.delete_chat(group).unwrap();
    become_company(&mut shop, "shop.example");
    ann.send(&conversation, "hello").unwrap();
    deliver(&mut ann, &mut shop);
    shop.send(&conversation, "Welcome").unwrap();
    deliver(&mut shop, &mut ann);
    let result = ann.receive(invite.to.queue(), invite.id, &invite.payload);
    assert!(result == Ok(Some(Event::Refused(Error::NoCompanies))));
}

#[test]
fn a_company_waits_for_customers_even_with_a_public_id() {
    let (mut shop, mut ann) = (company("shop.example"), client());
    let id = shop.publish(&relay("relay.example")).unwrap();
    let hers = ann.publish(&relay("relay.example")).unwrap();
    let first = shop.request(&hers, &relay("relay.example"), "", "Sale!");
    assert_eq!(first, Err(Error::MustWait));
    let invite = shop.invite(&relay("relay.example")).unwrap();
    let queue = invite.destination.address().queue();
    assert_eq!(shop.write(queue, "Sale!"), Err(Error::MustWait));
    assert_eq!(shop.chats().unwrap()[0].left, Some(0));

    let queue = ann
        .request(&id, &relay("relay.example"), "Ann", "Open today?")
        .unwrap();
    deliver(&mut ann, &mut shop);
    let number = shop.strangers().unwrap()[0].number;
    let answer = shop.accept_stranger(number).unwrap();
    // Her request counts as a message, on both sides.
    for _ in 0..MESSAGES_EACH {
        shop.write(answer, "Yes").unwrap();
    }
    assert_eq!(shop.write(answer, "Sale!"), Err(Error::MustWait));
    let events = deliver(&mut shop, &mut ann);
    assert!(
        !events
            .iter()
            .any(|event| matches!(event, Event::Refused(_)))
    );
    let chats = ann.chats().unwrap();
    let chat = chats.iter().find(|chat| chat.queue == queue).unwrap();
    assert_eq!(chat.unread, MESSAGES_EACH);
    let company = chat.company.as_ref().unwrap();
    assert_eq!(company.domain.to_string(), "shop.example");
}

#[test]
fn what_someone_wrote_before_becoming_a_company_waits_too() {
    let (mut shop, mut ann) = (client(), client());
    let invite = shop.invite(&relay("relay.example")).unwrap();
    let queue = invite.destination.address().queue();
    shop.write(queue, "Hello").unwrap();
    become_company(&mut shop, "shop.example");
    let conversation = ann.accept(&invite, &relay("relay.example")).unwrap();
    deliver(&mut ann, &mut shop);
    deliver(&mut shop, &mut ann);
    assert_eq!(shop.drafts(queue).unwrap().len(), 1);
    assert_eq!(chat(&mut ann, &conversation).unread, 0);
    ann.send(&conversation, "Hi").unwrap();
    deliver(&mut ann, &mut shop);
    deliver(&mut shop, &mut ann);
    assert!(shop.drafts(queue).unwrap().is_empty());
    assert_eq!(chat(&mut ann, &conversation).unread, 1);
}
