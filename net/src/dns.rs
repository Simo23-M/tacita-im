//! Asking the DNS for the proof that a domain names this device. See ADR 0023.
//!
//! Only the company's device does it, and only about its own domain. Answers are not
//! trusted: the core verifies the signatures in them.

use std::io::{self, Read, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpStream};
use std::time::Duration;

use dnssec_prover::query::{ProofBuilder, ProofBuildingError, QueryBuf};
use dnssec_prover::rr::{Name, TXT_TYPE};
use tacita_core::domain::Domain;

/// Public servers that verify signatures, as those of many networks do not. In order of
/// preference: Quad9, a Swiss foundation, and then Cloudflare.
pub const RESOLVERS: [SocketAddr; 3] = [
    SocketAddr::new(IpAddr::V4(Ipv4Addr::new(9, 9, 9, 9)), 53),
    SocketAddr::new(IpAddr::V4(Ipv4Addr::new(1, 1, 1, 1)), 53),
    SocketAddr::new(
        IpAddr::V6(Ipv6Addr::new(0x2620, 0xfe, 0, 0, 0, 0, 0, 0xfe)),
        53,
    ),
];

const TIMEOUT: Duration = Duration::from_secs(8);

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    #[error("no DNS server answers")]
    Unreachable,
    #[error("the domain has no such record")]
    NoRecord,
    #[error("the domain is not signed with DNSSEC")]
    NotSigned,
}

/// Collects the record of a domain with all the signatures up to the root.
pub fn prove(domain: &Domain, resolvers: &[SocketAddr]) -> Result<Vec<u8>, Error> {
    let name = format!("{}.", domain.record_name());
    let name = Name::try_from(name).map_err(|()| Error::NoRecord)?;
    let mut answers = resolvers.iter().map(|resolver| ask(*resolver, &name));
    // The next one only if there was no answer: a refusal would be the same.
    let answer = answers.find(|answer| *answer != Err(Error::Unreachable));
    answer.unwrap_or(Err(Error::Unreachable))
}

fn ask(resolver: SocketAddr, name: &Name) -> Result<Vec<u8>, Error> {
    let connect = || {
        let stream = TcpStream::connect_timeout(&resolver, TIMEOUT)?;
        stream.set_read_timeout(Some(TIMEOUT))?;
        stream.set_write_timeout(Some(TIMEOUT))?;
        io::Result::Ok(stream)
    };
    let unreachable = |_: io::Error| Error::Unreachable;
    let mut stream = connect().map_err(unreachable)?;
    let (mut proof, query) = ProofBuilder::new(name, TXT_TYPE);
    send(&mut stream, &query).map_err(unreachable)?;
    let mut first = true;
    while proof.awaiting_responses() {
        let response = receive(&mut stream).map_err(unreachable)?;
        let queries = proof
            .process_response(&response)
            .map_err(|error| explain(&error, first))?;
        first = false;
        for query in &queries {
            send(&mut stream, query).map_err(unreachable)?;
        }
    }
    let (proof, _) = proof.finish_proof().map_err(|()| Error::NotSigned)?;
    Ok(proof)
}

fn explain(error: &ProofBuildingError, first: bool) -> Error {
    match error {
        ProofBuildingError::NoSuchName => Error::NoRecord,
        // An answer without records, when it is the one about the domain.
        ProofBuildingError::InvalidResponse if first => Error::NoRecord,
        ProofBuildingError::Unauthenticated | ProofBuildingError::MissingRecord => Error::NotSigned,
        _ => Error::Unreachable,
    }
}

/// Over TCP each message is preceded by its length.
fn send(stream: &mut TcpStream, query: &[u8]) -> io::Result<()> {
    let length = u16::try_from(query.len()).map_err(io::Error::other)?;
    stream.write_all(&[&length.to_be_bytes(), query].concat())
}

fn receive(stream: &mut TcpStream) -> io::Result<QueryBuf> {
    let mut length = [0; 2];
    stream.read_exact(&mut length)?;
    let mut response = QueryBuf::new_zeroed(u16::from_be_bytes(length));
    stream.read_exact(&mut response)?;
    Ok(response)
}
