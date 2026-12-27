//! A DNS server that knows a few records.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;

use dnssec_prover::rr::{RR, Record as _};
use dnssec_prover::ser::write_rr;

/// What the header of an answer says.
const FOUND: u16 = 0x81a0;
pub const NOT_SIGNED: u16 = 0x8180;
pub const NO_SUCH_NAME: u16 = 0x8183;
pub const FAILED: u16 = 0x8182;

pub struct Dns {
    pub address: SocketAddr,
    /// How many times it was contacted.
    pub visits: Arc<AtomicUsize>,
}

/// Answers with the records asked for and their signatures.
pub fn serve(records: Vec<RR>) -> Dns {
    start(move |stream| {
        while let Some((query, name, kind)) = read_query(stream) {
            let about = |record: &&RR| match record {
                RR::RRSig(signature) => signature.ty == kind,
                record => record.ty() == kind,
            };
            let named = records.iter().filter(|r| r.name().as_str() == name);
            let found: Vec<_> = named.filter(about).collect();
            answer(stream, &query, FOUND, &found);
        }
    })
}

/// Answers every question with this and no records.
pub fn serve_status(status: u16) -> Dns {
    start(move |stream| {
        while let Some((query, ..)) = read_query(stream) {
            answer(stream, &query, status, &[]);
        }
    })
}

/// A server that has no such record, but the domain exists.
pub fn serve_nothing() -> Dns {
    serve_status(FOUND)
}

/// Hangs up at once.
pub fn serve_silence() -> Dns {
    start(|_| {})
}

fn start(talk: impl Fn(&mut TcpStream) + Send + 'static) -> Dns {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let visits = Arc::new(AtomicUsize::new(0));
    let counter = visits.clone();
    thread::spawn(move || {
        for stream in listener.incoming() {
            counter.fetch_add(1, Ordering::SeqCst);
            talk(&mut stream.unwrap());
        }
    });
    Dns { address, visits }
}

/// The whole query, the name in it and the type of records.
fn read_query(stream: &mut TcpStream) -> Option<(Vec<u8>, String, u16)> {
    let mut length = [0; 2];
    stream.read_exact(&mut length).ok()?;
    let mut query = vec![0; u16::from_be_bytes(length).into()];
    stream.read_exact(&mut query).ok()?;
    let mut name = String::new();
    let mut at = 12;
    while query[at] != 0 {
        let end = at + 1 + usize::from(query[at]);
        name += std::str::from_utf8(&query[at + 1..end]).unwrap();
        name += ".";
        at = end;
    }
    if name.is_empty() {
        name += ".";
    }
    let kind = u16::from_be_bytes([query[at + 1], query[at + 2]]);
    query.truncate(at + 5);
    Some((query, name, kind))
}

fn answer(stream: &mut TcpStream, query: &[u8], status: u16, records: &[&RR]) {
    let count = u16::try_from(records.len()).unwrap();
    let mut response = query[..2].to_vec();
    for number in [status, 1, count, 0, 0] {
        response.extend(number.to_be_bytes());
    }
    response.extend(&query[12..]);
    for record in records {
        write_rr(*record, 60, &mut response);
    }
    let length = u16::try_from(response.len()).unwrap();
    let _ = stream.write_all(&[&length.to_be_bytes(), response.as_slice()].concat());
}
