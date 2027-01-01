//! What a message means once decrypted: one byte for the kind, then the data.
//!
//! To add a kind, add a variant to [`Content`] and a number below. The compiler
//! then points out `encode` and `client.rs`; `decode` needs a new arm too. Never
//! reuse a number.
//!
//! What number to choose says what older versions do with it. They ignore those up to 63,
//! and show those from 64 to 127 as a message that they cannot read.

use crate::act::Act;
use crate::call::{CallSecret, RoomId};
use crate::device::groups::Owner;
use crate::device::{ConversationId, Identity, SIGNATURE_LEN};
use crate::domain::Domain;
use crate::extras::Extras;
use crate::hash::sha256;
use crate::mailbox::Destination;
use crate::media::{Kind, MAX_CAPTION, Media, Viewing};
use crate::poll::Poll;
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
const ARRIVED: u8 = 9;
const PICTURE: u8 = 10;
const OWNER: u8 = 11;
const CIRCLE: u8 = 12;
const CIRCLE_JOIN: u8 = 13;
const ACT: u8 = 14;
const LASTING: u8 = 15;
const REPLY: u8 = 64;
const ONCE: u8 = 65;
const EXTENDED: u8 = 66;
const POLL: u8 = 67;
/// Those still free for messages of later versions.
const FIRST_LATER: u8 = 68;
const LAST_LATER: u8 = 127;
/// Kept in the history of this device. Refused if it arrives from outside.
const NOTE: u8 = 128;
/// The same.
const CALL_RECORD: u8 = 129;
/// The same.
pub(crate) const GROUP_CALL_RECORD: u8 = 130;

/// The same.
const LATER: u8 = 131;
/// The same.
const SPENT: u8 = 132;
/// The same.
const DELETED: u8 = 133;

/// The first byte of a call: between two people, or in a group.
const PAIR: u8 = 0;
const GROUP: u8 = 1;

/// Longest name, in characters.
const MAX_NAME: usize = 60;
/// Largest picture of a person, in bytes: it travels in the envelope.
pub const MAX_PICTURE: usize = 24 * 1024;

/// What both sides call a message. It comes from the message as it travels, encrypted, so
/// that also those of older versions have one, and nothing has to be added to them.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct MessageId([u8; 16]);

impl MessageId {
    /// `sealed` as it comes from MLS, which never encrypts twice in the same way.
    pub(crate) fn of(sealed: &[u8]) -> Result<Self> {
        let hash = sha256(sealed)?;
        Ok(Self(*hash.first_chunk().expect("a hash is longer")))
    }

    pub(crate) fn from_bytes(bytes: [u8; 16]) -> Self {
        Self(bytes)
    }

    pub(crate) fn to_bytes(self) -> [u8; 16] {
        self.0
    }
}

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
    /// These messages from the recipient have arrived on the device of the sender. See
    /// ADR 0035.
    Arrived(Vec<MessageId>),
    /// What the sender looks like, a JPEG, or nothing. See ADR 0036.
    Picture(Vec<u8>),
    /// The sender is not the first device of its owner, who has signed for it. See ADR 0039.
    Owner(Owner),
    /// The sender wants to go on in this group, with all the devices of both people.
    Circle(ConversationId),
    /// The recipient can let the sender into it, with this key package.
    CircleJoin(ConversationId, Vec<u8>),
    /// The sender does something with a message of this chat. See ADR 0043.
    Act(MessageId, Act),
    /// How many seconds the next messages of this chat between two people last, or zero for
    /// ever. In a group its rules say it. See ADR 0044.
    Lasting(u32),
    /// Something that a person says, and more about it. It is around all the rest.
    With(Extras, Box<Content>),
    /// A text or a file that answers another message of the same chat. Only its id: each
    /// device shows what it has itself, so nobody can put words in the mouth of others.
    Reply(MessageId, Box<Content>),
    /// A photo that can be opened once, and for how long. See ADR 0038.
    Once(Media, Viewing),
    /// A question for whoever is in the chat, who answer with an act. See ADR 0046.
    Poll(Poll),
    /// A message from a later version, which this one cannot read. Never sent.
    Later,
    /// What remains of a file that could be opened once. Never sent: each device writes its
    /// own.
    Spent(Kind),
    /// What remains of a message that its author has deleted. Never sent: each device writes
    /// its own.
    Deleted,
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
    /// Someone reads with one device more, or less.
    Device(Identity, bool),
    /// Chose how many seconds the next messages last, or zero for ever.
    Lasting(u32),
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
    /// What there is to read or see, whether it answers something or not.
    pub fn body(&self) -> &Self {
        match self {
            Self::With(_, content) => content.body(),
            Self::Reply(_, body) => body,
            content => content,
        }
    }

    pub fn into_body(self) -> Self {
        match self {
            Self::With(_, content) => content.into_body(),
            Self::Reply(_, body) => *body,
            content => content,
        }
    }

    fn body_mut(&mut self) -> &mut Self {
        match self {
            Self::With(_, content) => content.body_mut(),
            Self::Reply(_, body) => body,
            content => content,
        }
    }

    pub fn extras(&self) -> Option<&Extras> {
        match self {
            Self::With(extras, _) => Some(extras),
            _ => None,
        }
    }

    /// The same, saying more about it.
    pub(crate) fn with_extras(self, change: impl FnOnce(&mut Extras)) -> Self {
        let (mut extras, content) = match self {
            Self::With(extras, content) => (extras, content),
            content => (Extras::default(), Box::new(content)),
        };
        change(&mut extras);
        Self::With(extras, content)
    }

    /// Whether it is something that a person says: it can be answered, and all the rest that
    /// is done with messages.
    pub fn is_said(&self) -> bool {
        matches!(
            self.body(),
            Self::Text(_)
                | Self::Media(_)
                | Self::Once(..)
                | Self::Poll(_)
                | Self::Spent(_)
                | Self::Later
        )
    }

    /// The message that this one answers.
    pub fn answers(&self) -> Option<MessageId> {
        match self {
            Self::With(_, content) => content.answers(),
            Self::Reply(id, _) => Some(*id),
            _ => None,
        }
    }

    /// The file of this message, if it has one.
    pub fn media(&self) -> Option<&Media> {
        match self.body() {
            Self::Media(media) | Self::Once(media, _) => Some(media),
            _ => None,
        }
    }

    /// What is written in it, or with its file. `None` if there is no place to write.
    pub(crate) fn words(&self) -> Option<&str> {
        match self.body() {
            Self::Text(text) => Some(text),
            Self::Media(media) => Some(&media.about.caption),
            _ => None,
        }
    }

    /// The same with other words. Fails with [`Error::Rejected`] if it cannot have them.
    pub(crate) fn with_words(mut self, words: &str) -> Result<Self> {
        match self.body_mut() {
            Self::Text(text) if !words.trim().is_empty() => words.clone_into(text),
            Self::Media(media) if words.len() <= MAX_CAPTION => {
                words.clone_into(&mut media.about.caption);
            }
            _ => return Err(Error::Rejected),
        }
        Ok(self)
    }

    /// The same for a device that must leave the file on the relay, for others to fetch.
    pub(crate) fn without_erase(mut self) -> Self {
        if let Self::Media(media) | Self::Once(media, _) = self.body_mut() {
            media.erase = None;
        }
        self
    }

    /// The same for a device that must not open it: a photo that can be opened once is as
    /// if it already had been.
    pub(crate) fn spent(self) -> Self {
        match self.body() {
            Self::Once(media, _) => {
                let kind = media.about.kind;
                self.with_body(Self::Spent(kind))
            }
            _ => self,
        }
    }

    /// The same with another body.
    pub(crate) fn with_body(mut self, body: Self) -> Self {
        *self.body_mut() = body;
        self
    }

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
            Self::Arrived(ids) => (ARRIVED, ids.iter().flat_map(|id| id.0).collect()),
            Self::Picture(picture) => (PICTURE, picture.clone()),
            Self::Owner(owner) => (
                OWNER,
                [owner.person.as_bytes(), &owner.signature[..]].concat(),
            ),
            Self::Circle(group) => (CIRCLE, group.as_bytes().to_vec()),
            Self::CircleJoin(group, key_package) => (CIRCLE_JOIN, about_group(group, key_package)),
            Self::Act(id, act) => (ACT, [&id.0[..], &act.encode()].concat()),
            Self::Lasting(seconds) => (LASTING, seconds.to_be_bytes().to_vec()),
            Self::With(extras, content) => (EXTENDED, encode_extended(extras, content)),
            Self::Reply(id, body) => (REPLY, [&id.0[..], &body.encode()].concat()),
            Self::Once(media, viewing) => (
                ONCE,
                [&[viewing.seconds()], media.encode().as_slice()].concat(),
            ),
            Self::Poll(poll) => (POLL, poll.encode()),
            Self::Later => (LATER, Vec::new()),
            Self::Spent(kind) => (SPENT, vec![kind.number()]),
            Self::Deleted => (DELETED, Vec::new()),
            Self::CallRecord(outcome) => (CALL_RECORD, outcome.encode()),
            Self::GroupCallRecord(call) => (GROUP_CALL_RECORD, call.encode()),
            Self::Note(note) => (NOTE, note.encode()),
        };
        [&[kind], data.as_slice()].concat()
    }

    /// Fails with [`Error::Unsupported`] for a kind added by a later version, unless it is a
    /// message: that is [`Content::Later`].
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
            MEDIA => match Media::decode(data) {
                Err(Error::Unsupported) => Ok(Self::Later),
                media => media.map(Self::Media),
            },
            CALL => match data.split_first() {
                Some((&PAIR, secret)) => CallSecret::decode(secret).map(Self::Call),
                Some((&GROUP, room)) => {
                    let room = room.try_into().map_err(|_| Error::Malformed)?;
                    Ok(Self::GroupCall(RoomId::from_bytes(room)))
                }
                Some(_) => Err(Error::Unsupported),
                None => Err(Error::Malformed),
            },
            ARRIVED => {
                let (ids, []) = data.as_chunks() else {
                    return Err(Error::Malformed);
                };
                Ok(Self::Arrived(ids.iter().copied().map(MessageId).collect()))
            }
            PICTURE => Ok(Self::Picture(data.to_vec())),
            OWNER => {
                let split = data.split_last_chunk::<SIGNATURE_LEN>();
                let (person, signature) = split.ok_or(Error::Malformed)?;
                Ok(Self::Owner(Owner {
                    person: Identity::from_bytes(person),
                    signature: *signature,
                }))
            }
            CIRCLE => Ok(Self::Circle(ConversationId::from_bytes(data.to_vec()))),
            CIRCLE_JOIN => {
                let (group, key_package) = read_group(data)?;
                Ok(Self::CircleJoin(group, key_package.to_vec()))
            }
            ACT => {
                let (id, act) = data.split_first_chunk().ok_or(Error::Malformed)?;
                Ok(Self::Act(MessageId(*id), Act::decode(act)?))
            }
            LASTING => {
                let seconds = data.try_into().map_err(|_| Error::Malformed)?;
                Ok(Self::Lasting(u32::from_be_bytes(seconds)))
            }
            EXTENDED => {
                let (length, rest) = data.split_first_chunk().ok_or(Error::Malformed)?;
                let split = rest.split_at_checked(u16::from_be_bytes(*length).into());
                let (extras, content) = split.ok_or(Error::Malformed)?;
                // As below.
                if content.first() == Some(&EXTENDED) {
                    return Err(Error::Malformed);
                }
                let (extras, content) = (Extras::decode(extras)?, Self::decode(content)?);
                match content.is_said() {
                    true => Ok(Self::With(extras, Box::new(content))),
                    false => Err(Error::Malformed),
                }
            }
            REPLY => {
                let (id, body) = data.split_first_chunk().ok_or(Error::Malformed)?;
                // Before reading it: one inside the other they could fill the stack.
                if let Some(&(REPLY | EXTENDED)) = body.first() {
                    return Err(Error::Malformed);
                }
                match Self::decode(body)? {
                    // Without its body there is nothing to answer with.
                    Self::Later => Ok(Self::Later),
                    body @ (Self::Text(_)
                    | Self::Media(_)
                    | Self::Once(..)
                    | Self::Poll(_)
                    | Self::Spent(_)) => Ok(Self::Reply(MessageId(*id), Box::new(body))),
                    _ => Err(Error::Malformed),
                }
            }
            ONCE => {
                let (&seconds, media) = data.split_first().ok_or(Error::Malformed)?;
                match Media::decode(media) {
                    Err(Error::Unsupported) => Ok(Self::Later),
                    media => {
                        let media = media?;
                        match media.about.check_once() {
                            Ok(()) => Ok(Self::Once(media, Viewing::from_seconds(seconds))),
                            // Perhaps a later version allows it.
                            Err(_) => Ok(Self::Later),
                        }
                    }
                }
            }
            POLL => match Poll::decode(data) {
                Err(Error::Unsupported) => Ok(Self::Later),
                poll => poll.map(Self::Poll),
            },
            LATER | FIRST_LATER..=LAST_LATER => Ok(Self::Later),
            SPENT => match data {
                &[kind] => Kind::from_number(kind)
                    .map(Self::Spent)
                    .ok_or(Error::Damaged),
                _ => Err(Error::Malformed),
            },
            DELETED if data.is_empty() => Ok(Self::Deleted),
            DELETED => Err(Error::Malformed),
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
const DEVICE_ADDED: u8 = 9;
const DEVICE_REMOVED: u8 = 10;
const TIMED: u8 = 11;

impl Note {
    fn encode(&self) -> Vec<u8> {
        let seconds;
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
            Self::Device(who, true) => (DEVICE_ADDED, who.as_bytes()),
            Self::Device(who, false) => (DEVICE_REMOVED, who.as_bytes()),
            Self::Lasting(lasting) => {
                seconds = lasting.to_be_bytes();
                (TIMED, &seconds[..])
            }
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
            DEVICE_ADDED => Self::Device(Identity::from_bytes(data), true),
            DEVICE_REMOVED => Self::Device(Identity::from_bytes(data), false),
            TIMED => {
                let seconds = data.try_into().map_err(|_| Error::Malformed)?;
                Self::Lasting(u32::from_be_bytes(seconds))
            }
            _ => return Err(Error::Unsupported),
        })
    }
}

/// The extras, preceded by their length in two bytes, and then the rest.
fn encode_extended(extras: &Extras, content: &Content) -> Vec<u8> {
    let extras = extras.encode();
    let length = u16::try_from(extras.len()).expect("they are few and short");
    [&length.to_be_bytes()[..], &extras, &content.encode()].concat()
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
    let visible: String = visible(name).collect();
    let short: String = visible.trim().chars().take(MAX_NAME).collect();
    short.trim_end().to_owned()
}

/// Without the characters described above.
pub(crate) fn visible(text: &str) -> impl Iterator<Item = char> {
    let invisible = |c: char| {
        c.is_control()
            || matches!(
                c,
                '\u{61c}' | '\u{200b}' | '\u{200e}' | '\u{200f}' | '\u{feff}'
            )
            || matches!(c, '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{2069}')
    };
    text.chars().filter(move |&c| !invisible(c))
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
        let ids = [1, 2].map(|byte| MessageId([byte; 16]));
        check(Content::Arrived(ids.to_vec()));
        check(Content::Picture(vec![1, 2, 3]));
        check(Content::Picture(Vec::new()));
        let mut bare = crate::media::photo();
        bare.preview.clear();
        bare.caption.clear();
        let (media, _) = Media::new(bare, 5, false).unwrap();
        let bodies = [
            Content::Text("sì".into()),
            Content::Once(media.clone(), Viewing::UntilClosed),
            Content::Once(media, Viewing::from_seconds(10)),
            Content::Poll(Poll::new("?", &["a".into(), "b".into()], true).unwrap()),
            Content::Spent(Kind::Photo),
        ];
        for body in bodies {
            check(body.clone());
            let answer = Content::Reply(ids[0], Box::new(body.clone()));
            check(answer.clone());
            let lasting = std::num::NonZeroU32::new(60);
            let more = answer.with_extras(|extras| extras.lasting = lasting);
            assert!(more.body() == &body && more.answers() == Some(ids[0]));
            assert!(more.is_said());
            check(more);
        }
        check(Content::Lasting(60));
        check(Content::Later);
        check(Content::Deleted);
        check(Content::Act(ids[0], Act::React("🌊".into())));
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
            Note::Lasting(60),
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

    /// What a version from before them does not show, and what it says that it cannot show.
    #[test]
    fn numbers_say_what_older_versions_do() {
        for kind in [ARRIVED, PICTURE, ACT, LASTING] {
            assert!(kind < 64);
        }
        for kind in [REPLY, ONCE, EXTENDED, POLL, FIRST_LATER, LAST_LATER] {
            assert!((64..128).contains(&kind));
        }
        assert!(Content::decode(&[63, 1]).err() == Some(Error::Unsupported));
        assert!(Content::decode(&[FIRST_LATER, 1]) == Ok(Content::Later));
        assert!(Content::decode(&[LAST_LATER]) == Ok(Content::Later));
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
        assert_eq!(error(&[ONCE]), Some(Error::Malformed));
        assert_eq!(error(&[REPLY, 1, 2]), Some(Error::Malformed));
        assert_eq!(error(&[EXTENDED, 0]), Some(Error::Malformed));
        assert_eq!(error(&[EXTENDED, 0, 1, TEXT]), Some(Error::Malformed));
        assert_eq!(error(&[EXTENDED, 0, 0, CLOSED]), Some(Error::Malformed));
        assert_eq!(error(&[LASTING, 1]), Some(Error::Malformed));
        assert_eq!(error(&[ARRIVED, 1, 2]), Some(Error::Malformed));
        assert_eq!(error(&[SPENT]), Some(Error::Malformed));
        assert_eq!(error(&[DELETED, 1]), Some(Error::Malformed));
        assert_eq!(error(&[ACT, 1]), Some(Error::Malformed));
        let later = [&[ACT][..], &[0; 16], &[99]].concat();
        assert_eq!(error(&later), Some(Error::Unsupported));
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

    #[test]
    fn answers_inside_answers_do_not_fill_the_stack() {
        let reply = [&[REPLY][..], &[7; 16]].concat();
        let more = vec![EXTENDED, 0, 0];
        let both = [reply.clone(), more.clone()].concat();
        for nested in [reply, more, both] {
            let bytes = [nested.repeat(4000), Content::Text("a".into()).encode()].concat();
            // As small as that of some phones.
            let thread = std::thread::Builder::new().stack_size(512 * 1024);
            let read = thread.spawn(move || Content::decode(&bytes).err());
            assert_eq!(read.unwrap().join().unwrap(), Some(Error::Malformed));
        }
    }
}
