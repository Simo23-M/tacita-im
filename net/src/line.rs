//! A connection to a room on the relay, for a call or a browser. See ADR 0028 and 0033.
//!
//! It starts as an HTTPS request like the others and then carries packets both ways, each
//! preceded by its length. A packet that cannot leave at once is of no use later, so ureq,
//! which is made for requests, does not fit.

use std::io::{self, Read as _, Write as _};
use std::net::{Shutdown, TcpStream, ToSocketAddrs as _};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use rustls::ClientConnection;
use tacita_core::address::RelayAddress;
use tacita_core::call::{RoomId, Side};
use ureq::http::uri::Authority;

use crate::relay::Error;
use crate::tls::TlsConnector;

const CONNECT: Duration = Duration::from_secs(5);
/// How long the relay can take to answer, or to take a packet.
const PATIENCE: Duration = Duration::from_secs(5);
const DEFAULT_PORT: u16 = 443;
/// Largest answer to the request, in bytes.
const MAX_ANSWER: usize = 8 * 1024;

/// A place in a room.
pub struct Joined {
    pub reader: Reader,
    pub writer: Writer,
    /// How many bytes the relay lets each side send in a second. Older ones do not say.
    pub rate: Option<u32>,
}

/// Which place to take in a room.
#[derive(Clone, Copy)]
pub enum Place {
    Pair(Side),
    /// A random number, always the same for one participation in a call.
    Group {
        seat: [u8; 16],
        /// Whether to be there also if nobody else is.
        create: bool,
    },
    /// In the room of a camera.
    Camera {
        seat: [u8; 16],
        /// Whether it is the one that shows.
        create: bool,
    },
    /// The device whose chats a browser shows. It can be there before the browser.
    Browser,
}

/// Enters the room. `None` if nobody is there, and this place cannot be the first.
pub fn join(relay: &RelayAddress, room: RoomId, place: Place) -> Result<Option<Joined>, Error> {
    let (connection, socket) = connect(relay)?;
    let line = Arc::new(Line {
        connection: Mutex::new(connection),
        socket,
    });
    let mut reader = Reader {
        line: line.clone(),
        waiting: Vec::new(),
    };
    let writer = Writer(line);
    let id = |bytes| format!("{:032x}", u128::from_be_bytes(bytes));
    let room = id(room.to_bytes());
    let (method, path) = match place {
        Place::Pair(Side::Caller) => ("GET", format!("/c/{room}/0")),
        Place::Pair(Side::Callee) => ("GET", format!("/c/{room}/1")),
        Place::Browser => ("GET", format!("/b/{room}")),
        Place::Group { seat, create } => {
            let method = if create { "PUT" } else { "GET" };
            (method, format!("/g/{room}/{}", id(seat)))
        }
        Place::Camera { seat, create } => {
            let method = if create { "PUT" } else { "GET" };
            (method, format!("/v/{room}/{}", id(seat)))
        }
    };
    let request = format!(
        "{method} {path} HTTP/1.1\r\nHost: {}\r\nUser-Agent: tacita\r\n\
         Connection: Upgrade\r\nUpgrade: tacita-call\r\n\r\n",
        relay.host(),
    );
    writer.send(request.as_bytes()).map_err(unreachable)?;
    let first = matches!(
        place,
        Place::Pair(Side::Caller)
            | Place::Group { create: true, .. }
            | Place::Camera { create: true, .. }
            | Place::Browser
    );
    let answer = reader.read_answer()?;
    match answer.status {
        101 => {}
        404 if !first => return Ok(None),
        404 => return Err(Error::TooOld),
        429 => return Err(Error::TooMuch),
        status => return Err(Error::Refused(status)),
    }
    // From now on silence is normal, and whoever uses the line decides how much.
    let limit = reader.line.socket.set_read_timeout(None);
    limit.map_err(unreachable)?;
    Ok(Some(Joined {
        reader,
        writer,
        rate: answer.rate,
    }))
}

fn connect(relay: &RelayAddress) -> Result<(ClientConnection, TcpStream), Error> {
    let authority: Authority = relay
        .host()
        .parse()
        .map_err(|error| ureq::Error::Http(ureq::http::Error::from(error)))?;
    // An IPv6 address is written between brackets.
    let host = authority.host().trim_matches(['[', ']']);
    let addresses = (host, authority.port_u16().unwrap_or(DEFAULT_PORT)).to_socket_addrs();
    let mut problem = io::Error::from(io::ErrorKind::NotFound);
    for address in addresses.map_err(unreachable)? {
        match TcpStream::connect_timeout(&address, CONNECT) {
            Ok(mut socket) => {
                let prepare = || {
                    socket.set_nodelay(true)?;
                    socket.set_read_timeout(Some(PATIENCE))?;
                    socket.set_write_timeout(Some(PATIENCE))
                };
                prepare().map_err(unreachable)?;
                let mut connection = TlsConnector::new(relay).connection(host)?;
                let done = connection.complete_io(&mut socket);
                done.map_err(crate::tls::explain)?;
                return Ok((connection, socket));
            }
            Err(error) => problem = error,
        }
    }
    Err(unreachable(problem))
}

fn unreachable(error: io::Error) -> Error {
    Error::Unreachable(error.into())
}

struct Line {
    /// Encrypts and decrypts, and never waits for the network: reading must not hold up
    /// writing, or the reverse.
    connection: Mutex<ClientConnection>,
    socket: TcpStream,
}

impl Line {
    fn with<T>(&self, work: impl FnOnce(&mut ClientConnection) -> io::Result<T>) -> io::Result<T> {
        let connection = self.connection.lock();
        work(&mut connection.unwrap_or_else(PoisonError::into_inner))
    }
}

/// The part of the relay's answer that matters.
struct Answer {
    status: u16,
    rate: Option<u32>,
}

impl Answer {
    fn parse(answer: &[u8]) -> Option<Self> {
        let mut lines = std::str::from_utf8(answer).ok()?.lines();
        let status = lines.next()?.strip_prefix("HTTP/1.1 ")?;
        let rate = lines
            .filter_map(|line| line.split_once(':'))
            .find(|(name, _)| name.eq_ignore_ascii_case("tacita-rate"))
            .and_then(|(_, value)| value.trim().parse().ok());
        Some(Self {
            status: status.get(..3)?.parse().ok()?,
            rate,
        })
    }
}

/// Reads the packets of the other side.
pub struct Reader {
    line: Arc<Line>,
    /// Bytes decrypted and not used yet.
    waiting: Vec<u8>,
}

impl Reader {
    /// Waits for a packet. An error means that the line is no longer there.
    pub fn receive(&mut self) -> io::Result<Vec<u8>> {
        loop {
            if let Some((length, rest)) = self.waiting.split_first_chunk() {
                let length = usize::from(u16::from_be_bytes(*length));
                if rest.len() >= length {
                    let packet = rest[..length].to_vec();
                    self.waiting.drain(..2 + length);
                    return Ok(packet);
                }
            }
            self.read_more()?;
        }
    }

    /// What the relay answers before the first packet.
    fn read_answer(&mut self) -> Result<Answer, Error> {
        let end = loop {
            // Whatever follows is already a packet.
            let end = self.waiting.windows(4).position(|four| four == b"\r\n\r\n");
            if let Some(end) = end {
                break end + 4;
            }
            if self.waiting.len() > MAX_ANSWER {
                return Err(Error::Malformed);
            }
            self.read_more().map_err(unreachable)?;
        };
        let answer: Vec<u8> = self.waiting.drain(..end).collect();
        Answer::parse(&answer).ok_or(Error::Malformed)
    }

    fn read_more(&mut self) -> io::Result<()> {
        let mut bytes = [0; 4096];
        let length = (&self.line.socket).read(&mut bytes)?;
        if length == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        let mut encrypted = &bytes[..length];
        let waiting = &mut self.waiting;
        self.line.with(|connection| {
            while !encrypted.is_empty() {
                connection.read_tls(&mut encrypted)?;
                let state = connection
                    .process_new_packets()
                    .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
                let start = waiting.len();
                waiting.resize(start + state.plaintext_bytes_to_read(), 0);
                connection.reader().read_exact(&mut waiting[start..])?;
                if state.peer_has_closed() {
                    return Err(io::ErrorKind::UnexpectedEof.into());
                }
            }
            Ok(())
        })
    }
}

/// Writes packets to the other side. When dropped, what was written still leaves, and
/// then the line ends. Use it from one thread.
pub struct Writer(Arc<Line>);

impl Writer {
    /// An error means that the line is no longer there.
    pub fn write(&self, packet: &[u8]) -> io::Result<()> {
        let length = u16::try_from(packet.len());
        let length = length.map_err(|_| io::ErrorKind::InvalidInput)?;
        self.send(&[&length.to_be_bytes()[..], packet].concat())
    }

    fn send(&self, bytes: &[u8]) -> io::Result<()> {
        let encrypted = self.0.with(|connection| {
            connection.writer().write_all(bytes)?;
            take_encrypted(connection)
        })?;
        (&self.0.socket).write_all(&encrypted)
    }

    /// Something that ends the line at once from any thread.
    pub fn cutter(&self) -> Cutter {
        Cutter(self.0.clone())
    }
}

impl Drop for Writer {
    fn drop(&mut self) {
        let goodbye = self.0.with(|connection| {
            connection.send_close_notify();
            take_encrypted(connection)
        });
        // If it fails there is no line to end. The reader goes on for a moment: closing
        // with something still to read would throw away the last packets too.
        let _ = goodbye.and_then(|bytes| (&self.0.socket).write_all(&bytes));
        let _ = self.0.socket.set_read_timeout(Some(PATIENCE));
        let _ = self.0.socket.shutdown(Shutdown::Write);
    }
}

pub struct Cutter(Arc<Line>);

impl Cutter {
    pub fn cut(&self) {
        let _ = self.0.socket.shutdown(Shutdown::Both);
    }
}

fn take_encrypted(connection: &mut ClientConnection) -> io::Result<Vec<u8>> {
    let mut encrypted = Vec::new();
    while connection.wants_write() {
        connection.write_tls(&mut encrypted)?;
    }
    Ok(encrypted)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_relay_may_say_how_much_it_carries() {
        let parse = |answer: &str| Answer::parse(answer.as_bytes()).map(|it| (it.status, it.rate));
        let upgrade = "HTTP/1.1 101 Switching Protocols\r\nupgrade: tacita-call\r\n";
        assert_eq!(parse(&format!("{upgrade}\r\n")), Some((101, None)));
        let with = |rate| parse(&format!("{upgrade}Tacita-Rate: {rate}\r\n\r\n"));
        assert_eq!(with("65536"), Some((101, Some(65536))));
        assert_eq!(with("much"), Some((101, None)));
        assert_eq!(parse("HTTP/1.1 4\r\n\r\n"), None);
        assert_eq!(parse("SSH-2.0\r\n\r\n"), None);
    }
}
