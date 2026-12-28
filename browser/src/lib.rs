//! The encrypted channel between a device and a browser that shows its chats. See ADR 0033.
//!
//! Both ends are here: the device runs [`Phone`], and the page [`Browser`], compiled to
//! WebAssembly. Neither knows of networks or time. They turn messages into packets, which
//! must arrive all and in order, and packets into messages.
//!
//! The browser shows a [`Code`] and waits in the [room](Code::room) that it names. The
//! device reads it, comes into the room, and both derive the keys. Each time one of the two
//! comes back they start again with new keys.

mod keys;
#[cfg(target_arch = "wasm32")]
mod page;
mod pieces;

use std::fmt;
use std::str::FromStr;

use sha2::{Digest as _, Sha256};
use x25519_dalek::{PublicKey, StaticSecret};
use zeroize::Zeroizing;

use keys::{Keys, Nonce, random, root};
use pieces::{Assembler, split};

pub use pieces::{MAX_MESSAGE, MAX_PACKET};

/// The first byte of a packet. The browser asks the device to start again.
const HI: u8 = 0;
/// The device starts. Followed by its public key and a random number.
const HELLO: u8 = 1;
/// The browser answers. Followed by the number of the device and one of its own.
const WELCOME: u8 = 2;
/// Followed by a piece of a message, encrypted.
const DATA: u8 = 3;

const PREFIX: &str = "TACITA-WEB:";
const CODE_LEN: usize = 32 + 32 + 16;

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Error {
    /// Not a code of this program.
    InvalidCode,
    /// Something is missing, repeated or altered. The two must meet again.
    Broken,
    /// More than [`MAX_MESSAGE`].
    TooLong,
    /// The system gives no random numbers.
    NoRandomness,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InvalidCode => "not the code of a page",
            Self::Broken => "the channel is broken",
            Self::TooLong => "the message is too long",
            Self::NoRandomness => "the system gives no random numbers",
        })
    }
}

impl std::error::Error for Error {}

/// What a page shows to be linked. Whoever reads it can show it their own chats, and nothing
/// else: it does not reveal what passes later.
#[derive(Clone, PartialEq, Eq)]
pub struct Code {
    /// The public key of the relay that served the page.
    pub relay: [u8; 32],
    public: [u8; 32],
    /// The relay does not know it, so it cannot take the place of either.
    secret: Zeroizing<[u8; 16]>,
}

impl Code {
    /// Where the two meet on the relay, which learns nothing else about the code.
    pub fn room(&self) -> [u8; 16] {
        let hash = Sha256::new()
            .chain_update(b"tacita browser room v1")
            .chain_update(self.public)
            .chain_update(self.secret.as_slice())
            .finalize();
        *hash.first_chunk().expect("a hash is longer")
    }
}

/// In capital letters, which make a smaller QR code.
impl fmt::Display for Code {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(PREFIX)?;
        let parts = [&self.relay[..], &self.public, self.secret.as_slice()];
        parts
            .iter()
            .copied()
            .flatten()
            .try_for_each(|byte| write!(f, "{byte:02X}"))
    }
}

impl FromStr for Code {
    type Err = Error;

    fn from_str(text: &str) -> Result<Self, Error> {
        let digits = text.trim().strip_prefix(PREFIX).ok_or(Error::InvalidCode)?;
        let valid = digits.len() == 2 * CODE_LEN && digits.bytes().all(|b| b.is_ascii_hexdigit());
        if !valid {
            return Err(Error::InvalidCode);
        }
        let mut bytes = Zeroizing::new([0; CODE_LEN]);
        for (at, byte) in bytes.iter_mut().enumerate() {
            let digits = digits.get(2 * at..2 * at + 2).ok_or(Error::InvalidCode)?;
            *byte = u8::from_str_radix(digits, 16).map_err(|_| Error::InvalidCode)?;
        }
        let (relay, rest) = bytes.split_first_chunk().ok_or(Error::InvalidCode)?;
        let (public, secret) = rest.split_first_chunk().ok_or(Error::InvalidCode)?;
        let secret = secret.try_into().map_err(|_| Error::InvalidCode)?;
        Ok(Self {
            relay: *relay,
            public: *public,
            secret: Zeroizing::new(secret),
        })
    }
}

/// What a packet brings.
#[derive(Debug, PartialEq, Eq)]
pub enum Received {
    Nothing,
    /// To send back at once.
    Reply(Vec<u8>),
    /// The other end is there, and has proved it. Whatever was not answered before this may
    /// have been lost.
    Linked,
    Message(Vec<u8>),
}

/// The keys of now, and what is arriving.
struct Session {
    ours: Nonce,
    theirs: Nonce,
    keys: Keys,
    /// The other end has used the same keys.
    proven: bool,
    assembler: Assembler,
}

impl Session {
    fn new(ours: Nonce, theirs: Nonce, keys: Keys) -> Self {
        Self {
            ours,
            theirs,
            keys,
            proven: false,
            assembler: Assembler::default(),
        }
    }

    fn seal(&mut self, message: &[u8]) -> Result<Vec<Vec<u8>>, Error> {
        if message.len() > MAX_MESSAGE {
            return Err(Error::TooLong);
        }
        split(message)
            .map(|piece| Ok([&[DATA][..], &self.keys.seal(&piece)?].concat()))
            .collect()
    }

    /// Says nothing, only that the keys are right.
    fn proof(&mut self) -> Result<Vec<u8>, Error> {
        let mut packets = self.seal(&[])?;
        packets.pop().ok_or(Error::Broken)
    }

    fn open(&mut self, piece: &[u8]) -> Result<Received, Error> {
        let piece = self.keys.open(piece)?;
        let message = self.assembler.add(&piece)?;
        if !std::mem::replace(&mut self.proven, true) {
            return Ok(Received::Linked);
        }
        Ok(match message {
            // A proof, repeated for no reason.
            Some(message) if message.is_empty() => Received::Nothing,
            Some(message) => Received::Message(message),
            None => Received::Nothing,
        })
    }
}

/// The end of the page.
pub struct Browser {
    code: Code,
    private: StaticSecret,
    /// The first device that has proved to know the code. No other can take its place.
    phone: Option<[u8; 32]>,
    session: Option<([u8; 32], Session)>,
}

impl Browser {
    /// `relay` is the public key of the one that served the page.
    pub fn new(relay: [u8; 32]) -> Result<Self, Error> {
        let private = StaticSecret::from(*random::<32>()?);
        Ok(Self {
            code: Code {
                relay,
                public: PublicKey::from(&private).to_bytes(),
                secret: random()?,
            },
            private,
            phone: None,
            session: None,
        })
    }

    pub fn code(&self) -> &Code {
        &self.code
    }

    /// Whether messages can be sent now.
    pub fn linked(&self) -> bool {
        (self.session.as_ref()).is_some_and(|(_, session)| session.proven)
    }

    /// It has entered the room, also again. Returns what to send.
    pub fn enter(&mut self) -> Vec<u8> {
        self.session = None;
        vec![HI]
    }

    /// Encrypts a message. Only once linked.
    pub fn seal(&mut self, message: &[u8]) -> Result<Vec<Vec<u8>>, Error> {
        let session = self.session.as_mut().filter(|(_, session)| session.proven);
        session.ok_or(Error::Broken)?.1.seal(message)
    }

    /// After [`Received::Linked`]: tells the device the same.
    pub fn proof(&mut self) -> Result<Vec<u8>, Error> {
        self.session.as_mut().ok_or(Error::Broken)?.1.proof()
    }

    /// Reads a packet. After an error enter the room again.
    pub fn receive(&mut self, packet: &[u8]) -> Result<Received, Error> {
        match packet.split_first() {
            Some((&HELLO, rest)) => self.greet(rest),
            Some((&DATA, piece)) => {
                let Some((phone, session)) = &mut self.session else {
                    return Ok(Received::Nothing);
                };
                let received = session.open(piece)?;
                self.phone = Some(*phone);
                Ok(received)
            }
            _ => Ok(Received::Nothing),
        }
    }

    fn greet(&mut self, hello: &[u8]) -> Result<Received, Error> {
        let (phone, theirs) = hello.split_first_chunk::<32>().ok_or(Error::Broken)?;
        let theirs: Nonce = theirs.try_into().map_err(|_| Error::Broken)?;
        if self.phone.is_some_and(|known| known != *phone) {
            return Ok(Received::Nothing);
        }
        let same = self.session.as_ref();
        let same = same.filter(|(who, session)| who == phone && session.theirs == theirs);
        // Repeated because the answer was late. The keys must not start again.
        let ours = match same {
            Some((_, session)) => session.ours,
            None => {
                let ours = *random()?;
                let root = root(&self.private, phone, &self.code, phone)?;
                let keys = Keys::new(&root, &theirs, &ours, false)?;
                self.session = Some((*phone, Session::new(ours, theirs, keys)));
                ours
            }
        };
        let welcome = [&[WELCOME][..], &theirs, &ours].concat();
        Ok(Received::Reply(welcome))
    }
}

/// The end of the device that has the chats.
pub struct Phone {
    public: [u8; 32],
    root: Zeroizing<[u8; 32]>,
    nonce: Nonce,
    session: Option<Session>,
}

impl Phone {
    /// For the page that has shown this code.
    pub fn new(code: &Code) -> Result<Self, Error> {
        let private = StaticSecret::from(*random::<32>()?);
        let public = PublicKey::from(&private).to_bytes();
        Ok(Self {
            root: root(&private, &code.public, code, &public)?,
            public,
            nonce: *random()?,
            session: None,
        })
    }

    /// Whether messages can be sent now.
    pub fn linked(&self) -> bool {
        self.session.as_ref().is_some_and(|session| session.proven)
    }

    /// It has entered the room, also again. Returns what to send.
    pub fn enter(&mut self) -> Result<Vec<u8>, Error> {
        self.session = None;
        self.nonce = *random()?;
        Ok(self.hello())
    }

    /// What to send again now and then until [`linked`](Phone::linked), because the page may
    /// not have been in the room yet.
    pub fn hello(&self) -> Vec<u8> {
        [&[HELLO][..], &self.public, &self.nonce].concat()
    }

    /// Encrypts a message. Only once linked.
    pub fn seal(&mut self, message: &[u8]) -> Result<Vec<Vec<u8>>, Error> {
        let session = self.session.as_mut().filter(|session| session.proven);
        session.ok_or(Error::Broken)?.seal(message)
    }

    /// Reads a packet. After an error enter the room again.
    pub fn receive(&mut self, packet: &[u8]) -> Result<Received, Error> {
        match packet.split_first() {
            Some((&HI, _)) => Ok(Received::Reply(self.enter()?)),
            Some((&WELCOME, rest)) => {
                let (ours, theirs) = rest.split_first_chunk().ok_or(Error::Broken)?;
                let theirs: Nonce = theirs.try_into().map_err(|_| Error::Broken)?;
                // Only the first answer to the last greeting: the relay may repeat others, and
                // the same keys must never count from zero twice.
                if self.session.is_some() || *ours != self.nonce {
                    return Ok(Received::Nothing);
                }
                let keys = Keys::new(&self.root, ours, &theirs, true)?;
                let session = Session::new(*ours, theirs, keys);
                Ok(Received::Reply(self.session.insert(session).proof()?))
            }
            Some((&DATA, piece)) => match &mut self.session {
                Some(session) => session.open(piece),
                None => Ok(Received::Nothing),
            },
            _ => Ok(Received::Nothing),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RELAY: [u8; 32] = [7; 32];

    /// The two meet, and return linked.
    fn meet(browser: &mut Browser, phone: &mut Phone) {
        let hello = phone.enter().unwrap();
        let welcome = reply(browser.receive(&hello));
        let proof = reply(phone.receive(&welcome));
        assert!(!browser.linked() && !phone.linked());
        assert_eq!(browser.receive(&proof), Ok(Received::Linked));
        let proof = browser.proof().unwrap();
        assert_eq!(phone.receive(&proof), Ok(Received::Linked));
        assert!(browser.linked() && phone.linked());
    }

    fn reply(received: Result<Received, Error>) -> Vec<u8> {
        match received {
            Ok(Received::Reply(packet)) => packet,
            other => panic!("not an answer: {other:?}"),
        }
    }

    fn pair() -> (Browser, Phone) {
        let mut browser = Browser::new(RELAY).unwrap();
        let code: Code = browser.code().to_string().parse().unwrap();
        let mut phone = Phone::new(&code).unwrap();
        assert_eq!(browser.enter(), [HI]);
        meet(&mut browser, &mut phone);
        (browser, phone)
    }

    fn deliver(
        packets: Vec<Vec<u8>>,
        mut receive: impl FnMut(&[u8]) -> Result<Received, Error>,
    ) -> Vec<u8> {
        let mut messages = Vec::new();
        for packet in packets {
            assert!(packet.len() <= MAX_PACKET);
            match receive(&packet).unwrap() {
                Received::Message(message) => messages.push(message),
                other => assert_eq!(other, Received::Nothing),
            }
        }
        assert_eq!(messages.len(), 1);
        messages.remove(0)
    }

    #[test]
    fn nothing_leaves_before_the_other_end_is_proven() {
        let mut browser = Browser::new(RELAY).unwrap();
        let mut phone = Phone::new(browser.code()).unwrap();
        let welcome = reply(browser.receive(&phone.enter().unwrap()));
        let proof = reply(phone.receive(&welcome));
        // Both have the keys, and neither knows whether the other has them too.
        assert_eq!(browser.seal(b"x"), Err(Error::Broken));
        assert_eq!(phone.seal(b"x"), Err(Error::Broken));
        assert_eq!(browser.receive(&proof), Ok(Received::Linked));
        assert!(browser.seal(b"x").is_ok());
        assert_eq!(phone.seal(b"x"), Err(Error::Broken));
    }

    #[test]
    fn the_room_depends_on_the_whole_code() {
        let code = Browser::new(RELAY).unwrap().code;
        let mut other = code.clone();
        other.secret[0] ^= 1;
        assert_ne!(code.room(), other.room());
        let mut other = code.clone();
        other.public[0] ^= 1;
        assert_ne!(code.room(), other.room());
    }

    #[test]
    fn messages_go_both_ways() {
        let (mut browser, mut phone) = pair();
        for length in [1, 509, 510, 16_381, 16_382, 100_000] {
            let message: Vec<u8> = (0..length).map(|at| (at % 251) as u8).collect();
            let sealed = browser.seal(&message).unwrap();
            assert_eq!(deliver(sealed, |it| phone.receive(it)), message);
            let sealed = phone.seal(&message).unwrap();
            assert_eq!(deliver(sealed, |it| browser.receive(it)), message);
        }
        let long = vec![0; MAX_MESSAGE + 1];
        assert_eq!(phone.seal(&long), Err(Error::TooLong));
    }

    #[test]
    fn short_messages_look_the_same() {
        let (mut browser, _) = pair();
        let mut length = |message: &[u8]| browser.seal(message).unwrap()[0].len();
        assert_eq!(length(b"si"), length(&[7; 500]));
        assert_ne!(length(b"si"), length(&[7; 600]));
    }

    #[test]
    fn they_can_meet_again() {
        let (mut browser, mut phone) = pair();
        let old = phone.seal(b"old").unwrap();
        // The page has lost its connection.
        let hi = browser.enter();
        assert!(!browser.linked() && browser.seal(b"x").is_err());
        assert_eq!(browser.receive(&old[0]), Ok(Received::Nothing));
        let hello = reply(phone.receive(&hi));
        assert!(!phone.linked() && phone.seal(b"x").is_err());
        let welcome = reply(browser.receive(&hello));
        // It was late, and the device has insisted.
        assert_eq!(reply(browser.receive(&phone.hello())), welcome);
        let proof = reply(phone.receive(&welcome));
        assert_eq!(phone.receive(&welcome), Ok(Received::Nothing));
        assert_eq!(browser.receive(&proof), Ok(Received::Linked));
        let proof = browser.proof().unwrap();
        assert_eq!(phone.receive(&proof), Ok(Received::Linked));
        // Now the device.
        meet(&mut browser, &mut phone);
        let sealed = phone.seal(b"new").unwrap();
        assert_eq!(deliver(sealed, |it| browser.receive(it)), b"new");
    }

    #[test]
    fn a_relay_cannot_change_anything() {
        let change = |alter: fn(&mut Vec<Vec<u8>>)| {
            let (mut browser, mut phone) = pair();
            let mut packets = phone.seal(b"one").unwrap();
            packets.extend(phone.seal(b"two").unwrap());
            packets.extend(phone.seal(b"three").unwrap());
            alter(&mut packets);
            let mut packets = packets.iter();
            packets.any(|packet| browser.receive(packet) == Err(Error::Broken))
        };
        assert!(!change(|_| {}));
        assert!(change(|packets| packets.swap(0, 1)));
        assert!(change(|packets| drop(packets.remove(1))));
        assert!(change(|packets| packets.insert(1, packets[0].clone())));
        assert!(change(|packets| packets[1][20] ^= 1));
        // Sent back to who wrote it.
        let (_, mut phone) = pair();
        let packet = phone.seal(b"one").unwrap().remove(0);
        assert_eq!(phone.receive(&packet), Err(Error::Broken));
    }

    #[test]
    fn what_was_said_before_is_useless() {
        let (mut browser, mut phone) = pair();
        let hello = phone.hello();
        let mut heard = phone.seal(b"one").unwrap();
        deliver(heard.clone(), |it| browser.receive(it));
        browser.enter();
        let hello_again = phone.enter().unwrap();
        assert_ne!(hello, hello_again);
        // The relay plays the same scene again.
        let old = reply(browser.receive(&hello));
        assert_eq!(browser.receive(&heard.remove(0)), Err(Error::Broken));
        assert_eq!(phone.receive(&old), Ok(Received::Nothing));
        assert!(!browser.linked());
    }

    #[test]
    fn only_who_has_read_the_code_is_believed() {
        let mut browser = Browser::new(RELAY).unwrap();
        // The relay knows the room, and perhaps the public key, but not the secret.
        let guess = Code {
            secret: Zeroizing::new([0; 16]),
            ..browser.code().clone()
        };
        let mut relay = Phone::new(&guess).unwrap();
        browser.enter();
        let welcome = reply(browser.receive(&relay.enter().unwrap()));
        let proof = reply(relay.receive(&welcome));
        assert_eq!(browser.receive(&proof), Err(Error::Broken));

        // The right one still can. Then nobody takes its place, not even with the code.
        let mut phone = Phone::new(browser.code()).unwrap();
        browser.enter();
        meet(&mut browser, &mut phone);
        let mut other = Phone::new(browser.code()).unwrap();
        let hello = other.enter().unwrap();
        assert_eq!(browser.receive(&hello), Ok(Received::Nothing));
        assert!(browser.linked());
        browser.enter();
        assert_eq!(browser.receive(&hello), Ok(Received::Nothing));
        meet(&mut browser, &mut phone);
    }

    #[test]
    fn a_public_key_that_fixes_the_secret_is_refused() {
        let mut browser = Browser::new(RELAY).unwrap();
        let hello = [&[HELLO][..], &[0; 32], &[1; 16]].concat();
        assert_eq!(browser.receive(&hello), Err(Error::Broken));
        let zero = Code {
            public: [0; 32],
            ..browser.code().clone()
        };
        assert!(Phone::new(&zero).is_err());
    }

    #[test]
    fn a_code_is_read_only_if_whole() {
        let code = Browser::new(RELAY).unwrap().code().clone();
        let text = code.to_string();
        assert!(text.starts_with("TACITA-WEB:0707") && text.len() == 11 + 160);
        assert!(format!(" {text}\n").parse() == Ok(code.clone()));
        let other = Browser::new(RELAY).unwrap().code().clone();
        assert!(code.room() != other.room());
        for wrong in [
            "",
            "TACITA-WEB:",
            &text[..text.len() - 2],
            &format!("{text}00"),
            &text.replace("07", "+7"),
            &text.replace("07", "é"),
            &text[1..],
        ] {
            assert!(wrong.parse::<Code>().is_err(), "{wrong}");
        }
    }

    #[test]
    fn nonsense_does_not_stop_it() {
        let (mut browser, mut phone) = pair();
        for packet in [&[][..], &[9], &[9, 9]] {
            assert_eq!(browser.receive(packet), Ok(Received::Nothing));
            assert_eq!(phone.receive(packet), Ok(Received::Nothing));
        }
        for packet in [&[HELLO][..], &[HELLO; 40], &[DATA], &[DATA; 600]] {
            assert_eq!(browser.receive(packet), Err(Error::Broken));
        }
        assert_eq!(phone.receive(&[WELCOME; 5]), Err(Error::Broken));
    }
}
