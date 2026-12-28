//! What a message means once decrypted: one byte for the kind, then the data.
//!
//! To add a kind, add a variant to [`Content`] and a number below. The compiler
//! then points out `encode` and `client.rs`; `decode` needs a new arm too. Never
//! reuse a number.

use crate::call::{CallSecret, RoomId};
use crate::device::{ConversationId, Identity};
use crate::domain::Domain;
use crate::mailbox::Destination;
use crate::media::Media;
use crate::{Error, Result};

const TEXT: u8 = 0;
const REPLY_ADDRESS: u8 = 1;
const CLOSED: u8 = 2;
const NAME: u8 = 3;
const GROUP_INVITE: u8 = 4;
const GROUP_JOIN: u8 = 5;
const COMPANY: u8 = 6;
const MEDIA: u8 = 7;
const CALL: u8 = 8;
/// Kept in the history of this device. Refused if it arrives from outside.
const NOTE: u8 = 128;
/// The same.
const CALL_RECORD: u8 = 129;
/// The same.
pub(crate) const GROUP_CALL_RECORD: u8 = 130;

/// The first byte of a call: between two people, or in a group.
const PAIR: u8 = 0;
const GROUP: u8 = 1;

/// Longest name, in characters.
const MAX_NAME: usize = 60;

#[derive(Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Content {
    Text(String),
    /// Where the sender wants to receive messages of this conversation.
    ReplyAddress(Destination),
    /// The sender has deleted the chat and will not receive anything more.
    Closed,
    /// How the sender wants to be called. Pass it through [`clean_name`].
    Name(String),
    /// The sender invites the recipient to a group with this name.
    GroupInvite(ConversationId, String),
    /// The sender accepts, with a key package made for that group.
    GroupJoin(ConversationId, Vec<u8>),
    /// The sender speaks for this domain, with a proof for [`crate::domain`]. From then on
    /// the chat has the limits of ADR 0023.
    Company(Domain, Vec<u8>),
    /// A photo, a recording or another file. The file itself travels separately.
    Media(Media),
    /// The sender is calling, and waits for the recipient in the room of the call. See
    /// ADR 0028.
    Call(CallSecret),
    /// The sender has started a call in this group, and whoever wants can enter its room.
    /// See ADR 0031.
    GroupCall(RoomId),
    /// How a call went. Never sent: each device writes its own.
    CallRecord(CallOutcome),
    /// The same for a call in a group.
    GroupCallRecord(PastGroupCall),
    /// Something that happened in a group. Never sent: each device writes its own.
    Note(Note),
}

/// What the author of a message, as recorded in the history, did in a group.
#[derive(Clone, PartialEq, Eq)]
pub enum Note {
    Created,
    Added(Identity),
    Removed(Identity),
    Left,
    Renamed(String),
    /// Made someone an administrator, or no longer one.
    Admin(Identity, bool),
    /// Allowed everyone to add people, or only administrators.
    Open(bool),
}

/// How a call ended, for whoever called and whoever was called.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CallOutcome {
    /// Nobody answered, or whoever called gave up.
    Unanswered,
    Declined,
    /// Who was called was in another call.
    Busy,
    /// They talked for this many seconds.
    Answered(u32),
}

/// What a device knows of a call in a group.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct PastGroupCall {
    pub room: RoomId,
    /// Nobody is there any more. Until then one can still enter.
    pub over: bool,
    /// For how many seconds this device took part, all together. Zero if never.
    pub talked: u32,
}

impl PastGroupCall {
    fn encode(self) -> Vec<u8> {
        let talked = self.talked.to_be_bytes();
        [&self.room.to_bytes()[..], &[u8::from(self.over)], &talked].concat()
    }

    fn decode(bytes: &[u8]) -> Result<Self> {
        let (room, rest) = bytes.split_first_chunk().ok_or(Error::Malformed)?;
        let &[over @ (0 | 1), a, b, c, d] = rest else {
            return Err(Error::Malformed);
        };
        Ok(Self {
            room: RoomId::from_bytes(*room),
            over: over == 1,
            talked: u32::from_be_bytes([a, b, c, d]),
        })
    }
}

impl Content {
    pub fn encode(&self) -> Vec<u8> {
        let (kind, data) = match self {
            Self::Text(text) => (TEXT, text.clone().into_bytes()),
            Self::ReplyAddress(address) => (REPLY_ADDRESS, address.to_string().into_bytes()),
            Self::Closed => (CLOSED, Vec::new()),
            Self::Name(name) => (NAME, name.clone().into_bytes()),
            Self::GroupInvite(group, name) => (GROUP_INVITE, about_group(group, name.as_bytes())),
            Self::GroupJoin(group, key_package) => (GROUP_JOIN, about_group(group, key_package)),
            Self::Company(domain, proof) => {
                (COMPANY, prefixed(domain.to_string().as_bytes(), proof))
            }
            Self::Media(media) => (MEDIA, media.encode()),
            Self::Call(secret) => (CALL, [&[PAIR], secret.encode().as_slice()].concat()),
            Self::GroupCall(room) => (CALL, [&[GROUP][..], &room.to_bytes()].concat()),
            Self::CallRecord(outcome) => (CALL_RECORD, outcome.encode()),
            Self::GroupCallRecord(call) => (GROUP_CALL_RECORD, call.encode()),
            Self::Note(note) => (NOTE, note.encode()),
        };
        [&[kind], data.as_slice()].concat()
    }

    /// Fails with [`Error::Unsupported`] for a kind added by a later version.
    pub fn decode(bytes: &[u8]) -> Result<Self> {
        let (kind, data) = bytes.split_first().ok_or(Error::Malformed)?;
        match *kind {
            TEXT => Ok(Self::Text(read_text(data)?.to_owned())),
            REPLY_ADDRESS => Ok(Self::ReplyAddress(read_text(data)?.parse()?)),
            CLOSED if data.is_empty() => Ok(Self::Closed),
            CLOSED => Err(Error::Malformed),
            NAME => Ok(Self::Name(read_text(data)?.to_owned())),
            GROUP_INVITE => {
                let (group, name) = read_group(data)?;
                Ok(Self::GroupInvite(group, read_text(name)?.to_owned()))
            }
            GROUP_JOIN => {
                let (group, key_package) = read_group(data)?;
                Ok(Self::GroupJoin(group, key_package.to_vec()))
            }
            COMPANY => {
                let (domain, proof) = read_prefixed(data)?;
                Ok(Self::Company(read_text(domain)?.parse()?, proof.to_vec()))
            }
            MEDIA => Media::decode(data).map(Self::Media),
            CALL => match data.split_first() {
                Some((&PAIR, secret)) => CallSecret::decode(secret).map(Self::Call),
                Some((&GROUP, room)) => {
                    let room = room.try_into().map_err(|_| Error::Malformed)?;
                    Ok(Self::GroupCall(RoomId::from_bytes(room)))
                }
                Some(_) => Err(Error::Unsupported),
                None => Err(Error::Malformed),
            },
            CALL_RECORD => CallOutcome::decode(data).map(Self::CallRecord),
            GROUP_CALL_RECORD => PastGroupCall::decode(data).map(Self::GroupCallRecord),
            NOTE => Ok(Self::Note(Note::decode(data)?)),
            _ => Err(Error::Unsupported),
        }
    }
}

const UNANSWERED: u8 = 0;
const DECLINED: u8 = 1;
const BUSY: u8 = 2;
const ANSWERED: u8 = 3;

impl CallOutcome {
    fn encode(self) -> Vec<u8> {
        match self {
            Self::Unanswered => vec![UNANSWERED],
            Self::Declined => vec![DECLINED],
            Self::Busy => vec![BUSY],
            Self::Answered(seconds) => [&[ANSWERED][..], &seconds.to_be_bytes()].concat(),
        }
    }

    fn decode(bytes: &[u8]) -> Result<Self> {
        match bytes {
            [UNANSWERED] => Ok(Self::Unanswered),
            [DECLINED] => Ok(Self::Declined),
            [BUSY] => Ok(Self::Busy),
            &[ANSWERED, a, b, c, d] => Ok(Self::Answered(u32::from_be_bytes([a, b, c, d]))),
            _ => Err(Error::Malformed),
        }
    }
}

const CREATED: u8 = 0;
const ADDED: u8 = 1;
const REMOVED: u8 = 2;
const LEFT: u8 = 3;
const RENAMED: u8 = 4;
const APPOINTED: u8 = 5;
const DISMISSED: u8 = 6;
const OPENED: u8 = 7;
const RESTRICTED: u8 = 8;

impl Note {
    fn encode(&self) -> Vec<u8> {
        let (kind, data) = match self {
            Self::Created => (CREATED, &[][..]),
            Self::Added(who) => (ADDED, who.as_bytes()),
            Self::Removed(who) => (REMOVED, who.as_bytes()),
            Self::Left => (LEFT, &[][..]),
            Self::Renamed(name) => (RENAMED, name.as_bytes()),
            Self::Admin(who, true) => (APPOINTED, who.as_bytes()),
            Self::Admin(who, false) => (DISMISSED, who.as_bytes()),
            Self::Open(true) => (OPENED, &[][..]),
            Self::Open(false) => (RESTRICTED, &[][..]),
        };
        [&[kind], data].concat()
    }

    fn decode(bytes: &[u8]) -> Result<Self> {
        let (kind, data) = bytes.split_first().ok_or(Error::Malformed)?;
        Ok(match *kind {
            CREATED => Self::Created,
            ADDED => Self::Added(Identity::from_bytes(data)),
            REMOVED => Self::Removed(Identity::from_bytes(data)),
            LEFT => Self::Left,
            RENAMED => Self::Renamed(read_text(data)?.to_owned()),
            APPOINTED => Self::Admin(Identity::from_bytes(data), true),
            DISMISSED => Self::Admin(Identity::from_bytes(data), false),
            OPENED => Self::Open(true),
            RESTRICTED => Self::Open(false),
            _ => return Err(Error::Unsupported),
        })
    }
}

fn about_group(group: &ConversationId, data: &[u8]) -> Vec<u8> {
    prefixed(group.as_bytes(), data)
}

fn read_group(data: &[u8]) -> Result<(ConversationId, &[u8])> {
    let (id, rest) = read_prefixed(data)?;
    Ok((ConversationId::from_bytes(id.to_vec()), rest))
}

/// `first`, preceded by its length in one byte, and then `rest`.
fn prefixed(first: &[u8], rest: &[u8]) -> Vec<u8> {
    let length = u8::try_from(first.len()).expect("ids and domains are shorter");
    [&[length], first, rest].concat()
}

fn read_prefixed(data: &[u8]) -> Result<(&[u8], &[u8])> {
    let (&length, rest) = data.split_first().ok_or(Error::Malformed)?;
    rest.split_at_checked(length.into()).ok_or(Error::Malformed)
}

/// A name that is safe to show in one line: short, and without the invisible characters
/// that could change how the text around it looks.
pub fn clean_name(name: &str) -> String {
    let invisible = |c: char| {
        c.is_control()
            || matches!(
                c,
                '\u{61c}' | '\u{200b}' | '\u{200e}' | '\u{200f}' | '\u{feff}'
            )
            || matches!(c, '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{2069}')
    };
    let visible: String = name.chars().filter(|&c| !invisible(c)).collect();
    let short: String = visible.trim().chars().take(MAX_NAME).collect();
    short.trim_end().to_owned()
}

fn read_text(data: &[u8]) -> Result<&str> {
    std::str::from_utf8(data).map_err(|_| Error::Malformed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::address::RelayAddress;
    use crate::mailbox::Mailbox;

    // `Content` has no `Debug`, so that a message cannot end up in a log.
    fn check(content: Content) {
        assert!(Content::decode(&content.encode()) == Ok(content));
    }

    #[test]
    fn every_kind_survives_a_round_trip() {
        check(Content::Text(String::new()));
        check(Content::Text("ciao 🤫".into()));
        check(Content::Closed);
        check(Content::Name("Zoë".into()));
        let group = ConversationId::from_bytes(vec![7; 16]);
        check(Content::GroupInvite(group.clone(), "Gita 🏔".into()));
        check(Content::GroupJoin(group, vec![0, 255]));
        check(Content::Company(
            "shop.example".parse().unwrap(),
            vec![0, 255],
        ));
        let (media, _) = Media::new(crate::media::photo(), 5, false).unwrap();
        check(Content::Media(media));
        check(Content::Call(CallSecret::new().unwrap()));
        let room = RoomId::new().unwrap();
        check(Content::GroupCall(room));
        for (over, talked) in [(false, 0), (true, 70_000)] {
            check(Content::GroupCallRecord(PastGroupCall {
                room,
                over,
                talked,
            }));
        }
        for outcome in [
            CallOutcome::Unanswered,
            CallOutcome::Declined,
            CallOutcome::Busy,
            CallOutcome::Answered(70_000),
        ] {
            check(Content::CallRecord(outcome));
        }
        let who = Identity::from_bytes(&[3; 32]);
        for note in [
            Note::Created,
            Note::Added(who.clone()),
            Note::Removed(who.clone()),
            Note::Left,
            Note::Renamed("Gita".into()),
            Note::Admin(who.clone(), true),
            Note::Admin(who, false),
            Note::Open(true),
            Note::Open(false),
        ] {
            check(Content::Note(note));
        }
        let relay = RelayAddress::new([1; 32], "relay.example").unwrap();
        let mailbox = Mailbox::new(&relay).unwrap();
        check(Content::ReplyAddress(mailbox.destination().unwrap()));
    }

    #[test]
    fn names_are_made_safe_to_show() {
        assert_eq!(clean_name("  Zoë 👩‍🚀 "), "Zoë 👩‍🚀");
        assert_eq!(clean_name("Bob\n\u{202e}ecilA\u{200b}"), "BobecilA");
        assert_eq!(clean_name("\u{2066}\t \u{feff}"), "");
        assert_eq!(clean_name(&"é".repeat(100)), "é".repeat(60));
        let cut_at_a_space = format!("{} b", "a".repeat(59));
        assert_eq!(clean_name(&cut_at_a_space), "a".repeat(59));
    }

    #[test]
    fn bad_content_is_reported() {
        let error = |bytes: &[u8]| Content::decode(bytes).err();
        assert_eq!(error(b""), Some(Error::Malformed));
        assert_eq!(error(&[TEXT, 0xff]), Some(Error::Malformed));
        assert_eq!(error(&[REPLY_ADDRESS, b'x']), Some(Error::Malformed));
        assert_eq!(error(&[CLOSED, 0]), Some(Error::Malformed));
        assert_eq!(error(&[NAME, 0xff]), Some(Error::Malformed));
        assert_eq!(error(&[200, 1, 2]), Some(Error::Unsupported));
        assert_eq!(error(&[GROUP_INVITE]), Some(Error::Malformed));
        assert_eq!(error(&[GROUP_JOIN, 5, 1, 2]), Some(Error::Malformed));
        assert_eq!(error(&[COMPANY, 9, b'a']), Some(Error::Malformed));
        assert_eq!(error(&[COMPANY, 1, b'a']), Some(Error::InvalidDomain));
        assert_eq!(error(&[MEDIA, 0]), Some(Error::Malformed));
        assert_eq!(error(&[CALL]), Some(Error::Malformed));
        assert_eq!(error(&[CALL, PAIR, 1]), Some(Error::Malformed));
        assert_eq!(error(&[CALL, GROUP, 1]), Some(Error::Malformed));
        assert_eq!(error(&[CALL, 2, 1]), Some(Error::Unsupported));
        assert_eq!(error(&[GROUP_CALL_RECORD, 1]), Some(Error::Malformed));
        let odd = [&[GROUP_CALL_RECORD][..], &[0; 16], &[2, 0, 0, 0, 0]].concat();
        assert_eq!(error(&odd), Some(Error::Malformed));
        assert_eq!(error(&[CALL_RECORD, 3, 1]), Some(Error::Malformed));
        assert_eq!(error(&[NOTE]), Some(Error::Malformed));
        assert_eq!(error(&[NOTE, 99]), Some(Error::Unsupported));
    }
}
