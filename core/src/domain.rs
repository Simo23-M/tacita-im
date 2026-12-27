//! Proving that a chat is with whoever controls a web domain. See ADR 0023.
//!
//! The owner publishes a device's identity in the DNS, as a text record under the
//! domain. Domains with DNSSEC sign their records, and those signatures lead up to keys
//! that everyone knows. Records and signatures together are a *proof*, which travels in
//! the chat and is checked here without asking anyone: neither the relay nor a DNS
//! server learns who talks with which company.

use std::fmt;
use std::ops::RangeInclusive;
use std::str::FromStr;

use dnssec_prover::rr::{Name, RR};
use dnssec_prover::ser::parse_rr_stream;
use dnssec_prover::validation::{ValidationError, verify_rr_stream};

use crate::device::Identity;
use crate::{Error, Result, hex};

/// Longest domain. With the label in front it stays within the limit of the DNS.
const MAX_DOMAIN: usize = 240;

/// Longest proof accepted. Real ones take a few thousand bytes.
pub(crate) const MAX_PROOF: usize = 24 * 1024;

const DAY: u64 = 24 * 60 * 60;

/// How long a proof counts after its signatures expire, in seconds. Some domains sign for
/// two days at a time, and a message may wait on the relay for thirty.
const GRACE: u64 = 30 * DAY;

/// A web domain, in lowercase and without the final dot. International names are in their
/// `xn--` form, so that no letter can pass for another.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Domain(String);

impl Domain {
    /// Where the owner publishes the identities that speak for the domain.
    pub fn record_name(&self) -> String {
        format!("_tacita.{}", self.0)
    }
}

/// What to publish there. A domain can have many, one for each device.
pub fn record_value(identity: &Identity) -> String {
    format!("tacita={}", hex::text(identity.as_bytes()))
}

impl fmt::Display for Domain {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl FromStr for Domain {
    type Err = Error;

    fn from_str(text: &str) -> Result<Self> {
        let labels: Vec<_> = text.split('.').collect();
        let allowed = |c: u8| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-';
        let valid = |label: &&str| {
            (1..=63).contains(&label.len())
                && label.bytes().all(allowed)
                && !label.starts_with('-')
                && !label.ends_with('-')
        };
        // Not an IP address.
        let named = labels
            .last()
            .is_some_and(|last| !last.parse::<u32>().is_ok());
        if text.len() > MAX_DOMAIN || labels.len() < 2 || !labels.iter().all(valid) || !named {
            return Err(Error::InvalidDomain);
        }
        Ok(Self(text.to_owned()))
    }
}

/// What the DNS says about a name, once its signatures have been verified.
pub struct Answer {
    pub texts: Vec<String>,
    /// When the signatures count, in seconds since 1970.
    pub signed: RangeInclusive<u64>,
}

/// Verifies the signatures of a proof and looks up a name in it.
pub type Verify = fn(proof: &[u8], name: &str) -> Result<Answer>;

/// Trusts the root keys of the DNS.
pub fn verify(proof: &[u8], name: &str) -> Result<Answer> {
    let name = Name::try_from(format!("{name}.")).map_err(|()| Error::Malformed)?;
    let records = parse_rr_stream(proof).map_err(|()| Error::Malformed)?;
    let verified = verify_rr_stream(&records).map_err(|error| match error {
        ValidationError::UnsupportedAlgorithm => Error::Unsupported,
        _ => Error::Rejected,
    })?;
    let texts = verified.resolve_name(&name).into_iter();
    let texts = texts.filter_map(|record| match record {
        RR::Txt(text) => String::from_utf8(text.data.as_vec()).ok(),
        _ => None,
    });
    Ok(Answer {
        texts: texts.collect(),
        signed: verified.valid_from..=verified.expires,
    })
}

/// Checks that `domain` has published `identity`. Returns until when to believe it.
pub(crate) fn check(
    verify: Verify,
    domain: &Domain,
    proof: &[u8],
    identity: &Identity,
    now: u64,
) -> Result<u64> {
    if proof.len() > MAX_PROOF {
        return Err(Error::Rejected);
    }
    let answer = verify(proof, &domain.record_name())?;
    // A clock may be a little behind.
    let begun = *answer.signed.start() <= now.saturating_add(DAY);
    // Some domains sign for years, but the badge says that the check was recent.
    let until = (*answer.signed.end()).min(now).saturating_add(GRACE);
    let published = answer.texts.contains(&record_value(identity));
    if !begun || until <= now || !published {
        return Err(Error::Rejected);
    }
    Ok(until)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Real records of a real domain, signed in December 2026. They come from the tests of
    /// `dnssec-prover` (MIT or Apache-2.0).
    const REAL: &[u8] = include_bytes!("../tests/data/dnssec.proof");
    const REAL_NAME: &str = "matt.user._bitcoin-payment.mattcorallo.com";

    fn me() -> Identity {
        Identity::from_bytes(&[7; 32])
    }

    #[test]
    fn real_signatures_are_verified_up_to_the_root() {
        let answer = verify(REAL, REAL_NAME).unwrap();
        assert_eq!(answer.texts.len(), 2);
        assert!(answer.texts[0].starts_with("bitcoin:") || answer.texts[1].starts_with("bitcoin:"));
        assert_eq!(answer.signed, 1_796_616_000..=1_797_088_249);
        // It says nothing about other names.
        assert!(verify(REAL, "mattcorallo.com").unwrap().texts.is_empty());
    }

    #[test]
    fn an_altered_proof_is_never_believed() {
        let real = verify(REAL, REAL_NAME).unwrap().texts;
        for position in (0..REAL.len()).step_by(23) {
            let mut altered = REAL.to_vec();
            altered[position] ^= 1;
            // Some changes only touch what is not signed, such as how long to cache.
            if let Ok(answer) = verify(&altered, REAL_NAME) {
                assert!(answer.texts.iter().all(|text| real.contains(text)));
            }
        }
        for length in (0..REAL.len()).step_by(300) {
            let answer = verify(&REAL[..length], REAL_NAME);
            assert!(answer.is_err() || answer.unwrap().texts.is_empty());
        }
    }

    #[test]
    fn only_plain_domains_are_accepted() {
        for good in ["shop.example", "a.b-c.xn--p1ai", "1.example"] {
            assert_eq!(good.parse::<Domain>().unwrap().to_string(), good);
        }
        let long = format!("{}.example", "a".repeat(64));
        let longer = format!("{}example", "abcdefg.".repeat(30));
        for bad in [
            "",
            "example",
            "Shop.example",
            "shop.example.",
            ".example",
            "a..example",
            "-a.example",
            "a-.example",
            "caffè.example",
            "a b.example",
            "_a.example",
            "192.0.2.1",
            &long,
            &longer,
        ] {
            assert_eq!(bad.parse::<Domain>(), Err(Error::InvalidDomain), "{bad}");
        }
    }

    /// The proof is the text of the record, and its signature lasts from 100 to 200 days.
    fn fake(proof: &[u8], name: &str) -> Result<Answer> {
        assert_eq!(name, "_tacita.shop.example");
        Ok(Answer {
            texts: vec![
                "something else".into(),
                String::from_utf8(proof.to_vec()).unwrap(),
            ],
            signed: 100 * DAY..=200 * DAY,
        })
    }

    fn believed(proof: &str, day: u64) -> Result<u64> {
        let domain = "shop.example".parse().unwrap();
        let until = check(fake, &domain, proof.as_bytes(), &me(), day * DAY)?;
        Ok(until / DAY)
    }

    #[test]
    fn a_proof_counts_for_thirty_days_after_the_check() {
        let mine = record_value(&me());
        assert_eq!(mine, format!("tacita={}", "07".repeat(32)));
        assert_eq!(believed(&mine, 150), Ok(180));
        assert_eq!(believed(&mine, 200), Ok(230));
        // It waited on the relay while its signatures expired.
        assert_eq!(believed(&mine, 229), Ok(230));
        assert_eq!(believed(&mine, 230), Err(Error::Rejected));
        // This clock is a little behind, or a lot.
        assert_eq!(believed(&mine, 99), Ok(129));
        assert_eq!(believed(&mine, 98), Err(Error::Rejected));
    }

    #[test]
    fn the_domain_must_name_this_identity() {
        let other = record_value(&Identity::from_bytes(&[8; 32]));
        assert_eq!(believed(&other, 150), Err(Error::Rejected));
        assert_eq!(believed("", 150), Err(Error::Rejected));
    }

    #[test]
    fn a_huge_proof_is_not_even_read() {
        let always = |_: &[u8], _: &str| {
            Ok(Answer {
                texts: vec![record_value(&me())],
                signed: 0..=DAY,
            })
        };
        let domain = "shop.example".parse().unwrap();
        let try_length = |length| check(always, &domain, &vec![0; length], &me(), DAY);
        assert_eq!(try_length(MAX_PROOF), Ok(31 * DAY));
        assert_eq!(try_length(MAX_PROOF + 1), Err(Error::Rejected));
    }
}
