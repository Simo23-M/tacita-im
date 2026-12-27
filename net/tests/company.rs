//! Proving a domain and telling the others.

mod common;
#[path = "common/dns.rs"]
mod dns;

use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use common::{User, connect, start_relay};
use dnssec_prover::rr::{Name, RR, RRSig, Txt};
use dnssec_prover::ser::parse_rr_stream;
use tacita_core::client::Client;
use tacita_core::domain::{self, Answer, Domain, record_value};
use tacita_core::store::Store;
use tacita_net::dns::{Error, prove};
use tacita_net::messenger;
use tacita_relay::tls::RelayKey;

const REAL: &[u8] = include_bytes!("../../core/tests/data/dnssec.proof");
/// Where [`REAL`] has its text records.
const REAL_NAME: &str = "matt.user._bitcoin-payment.mattcorallo.com.";

fn shop() -> Domain {
    "shop.example".parse().unwrap()
}

/// Real records, but for the name at the end of the chain.
fn renamed() -> Vec<RR> {
    let mut records = parse_rr_stream(REAL).unwrap();
    let ours = || Name::try_from("_tacita.shop.example.").unwrap();
    for record in &mut records {
        match record {
            RR::Txt(text) => text.name = ours(),
            RR::RRSig(signature) if signature.name.as_str() == REAL_NAME => signature.name = ours(),
            _ => {}
        }
    }
    records
}

#[test]
fn a_proof_has_everything_up_to_the_root() {
    let dns = dns::serve(renamed());
    let proof = prove(&shop(), &[dns.address]).unwrap();
    // The same records as in the original, so with the name back it is valid.
    let mut records = parse_rr_stream(&proof).unwrap();
    for record in &mut records {
        match record {
            RR::Txt(text) => text.name = REAL_NAME.try_into().unwrap(),
            RR::RRSig(sig) if sig.name.ends_with("shop.example.") => {
                sig.name = REAL_NAME.try_into().unwrap();
            }
            _ => {}
        }
    }
    let mut original = Vec::new();
    for record in &records {
        dnssec_prover::ser::write_rr(record, 60, &mut original);
    }
    let answer = domain::verify(&original, REAL_NAME.trim_end_matches('.')).unwrap();
    assert_eq!(answer.texts.len(), 2);
    // With the false name it is not.
    let refused = domain::verify(&proof, &shop().record_name());
    assert!(matches!(refused, Err(tacita_core::Error::Rejected)));
}

#[test]
fn problems_are_told_apart() {
    let ask = |dns: dns::Dns| prove(&shop(), &[dns.address]);
    let no_such_name = dns::serve_status(dns::NO_SUCH_NAME);
    assert_eq!(ask(no_such_name), Err(Error::NoRecord));
    assert_eq!(ask(dns::serve_nothing()), Err(Error::NoRecord));
    let not_signed = dns::serve_status(dns::NOT_SIGNED);
    assert_eq!(ask(not_signed), Err(Error::NotSigned));
    let failed = dns::serve_status(dns::FAILED);
    assert_eq!(ask(failed), Err(Error::Unreachable));
    assert_eq!(ask(dns::serve_silence()), Err(Error::Unreachable));
    assert_eq!(prove(&shop(), &[]), Err(Error::Unreachable));
}

#[test]
fn another_server_is_asked_only_if_the_first_does_not_answer() {
    let (silent, good) = (dns::serve_silence(), dns::serve(renamed()));
    assert!(prove(&shop(), &[silent.address, good.address]).is_ok());
    let (clear, good) = (dns::serve_status(dns::NO_SUCH_NAME), dns::serve(renamed()));
    let answer = prove(&shop(), &[clear.address, good.address]);
    assert_eq!(answer, Err(Error::NoRecord));
    assert_eq!(good.visits.load(Ordering::SeqCst), 0);
}

/// Believes a proof without looking at its signatures.
fn gullible(proof: &[u8], name: &str) -> tacita_core::Result<Answer> {
    let records = parse_rr_stream(proof).map_err(|()| tacita_core::Error::Malformed)?;
    let text = |record: &RR| match record {
        RR::Txt(text) if text.name.as_str() == format!("{name}.") => {
            String::from_utf8(text.data.as_vec()).ok()
        }
        _ => None,
    };
    Ok(Answer {
        texts: records.iter().filter_map(text).collect(),
        signed: 0..=u64::MAX,
    })
}

fn until(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !done() {
        assert!(Instant::now() < deadline, "still waiting: {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn a_company_proves_its_domain_and_can_be_blocked() {
    let (_runtime, relay) = start_relay("127.0.0.1:0", &RelayKey::generate().unwrap());
    let client = || Client::trusting(Store::in_memory().unwrap(), gullible).unwrap();
    let mut owner = client();
    let mut records = renamed();
    records.retain(|record| !matches!(record, RR::Txt(_)));
    let text = record_value(&owner.identity().unwrap());
    records.push(RR::Txt(Txt {
        name: "_tacita.shop.example.".try_into().unwrap(),
        data: text.as_str().try_into().unwrap(),
    }));
    let signed = |record: &RR| matches!(record, RR::RRSig(RRSig { ty: 16, .. }));
    assert!(records.iter().any(signed));

    let dns = dns::serve(records);
    let company = User::start_asking(owner, vec![dns.address]);
    let ann = User::start(client());
    company.messenger.become_company(&shop()).unwrap();
    connect(&relay, &company, &ann);
    until("the badge", || ann.chats()[0].company.is_some());
    assert_eq!(ann.chats()[0].company.as_ref().unwrap().domain, shop());

    ann.messenger.block(ann.chats()[0].queue).unwrap();
    until("the company to know", || company.chats()[0].closed);
    until("the queue to be gone", || {
        let queues = ann.messenger.with_client(Client::queues_to_delete);
        queues.unwrap().is_empty()
    });

    let nobody = User::start_asking(client(), vec![dns.address]);
    let refused = nobody.messenger.become_company(&shop());
    let error = tacita_core::Error::Rejected;
    assert!(matches!(refused, Err(messenger::Error::Core(e)) if e == error));
}
