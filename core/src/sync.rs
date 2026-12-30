//! What the devices of one person tell each other, and nobody else. See ADR 0039.
//!
//! It travels in the group that only they are in. Everything about a chat names it by its
//! conversation, which is the same on all of them, and a message by its [`MessageId`].

use crate::act::Act;
use crate::address::RelayAddress;
use crate::content::{CallOutcome, Content, MessageId};
use crate::device::{ConversationId, Identity, SIGNATURE_LEN};
use crate::mailbox::Destination;
use crate::nickname::{NameKey, Nickname};
use crate::{Error, Result};

/// First byte of what a new device and the first one say before they share a group.
const HELLO: u8 = 1;
const APPROVED: u8 = 2;
const KEY: u8 = 3;

/// While linking. It is sealed for the recipient, and nobody has signed it: see
/// `client/devices.rs` for what is checked.
#[derive(PartialEq, Eq)]
pub(crate) enum Linking {
    /// The new device: who it is, where to answer and what to call it.
    Hello(Identity, Destination, String),
    /// The first one signs for it, and says which group it will be let into.
    Approved([u8; SIGNATURE_LEN], ConversationId),
    /// The new device again, now with what lets it in.
    Key(Vec<u8>),
}

impl Linking {
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Writer(Vec::new());
        match self {
            Self::Hello(identity, destination, name) => {
                out.byte(HELLO);
                out.bytes(identity.as_bytes());
                out.bytes(destination.to_string().as_bytes());
                out.bytes(name.as_bytes());
            }
            Self::Approved(signature, group) => {
                out.byte(APPROVED);
                out.bytes(signature);
                out.bytes(group.as_bytes());
            }
            Self::Key(key_package) => {
                out.byte(KEY);
                out.bytes(key_package);
            }
        }
        out.0
    }

    pub fn decode(bytes: &[u8]) -> Result<Self> {
        let mut data = Reader(bytes);
        let message = match data.byte()? {
            HELLO => Self::Hello(data.identity()?, data.text()?.parse()?, data.owned_text()?),
            APPROVED => {
                let signature = data.bytes()?.try_into().map_err(|_| Error::Malformed)?;
                Self::Approved(signature, data.id()?)
            }
            KEY => Self::Key(data.bytes()?.to_vec()),
            _ => return Err(Error::Unsupported),
        };
        data.end()?;
        Ok(message)
    }
}

/// A chat between two people, as a device that does not have it yet must know it.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct SharedChat {
    pub id: ConversationId,
    pub person: Identity,
    /// The group with all the devices of the two: see `groups.kind` in schema_12.sql.
    pub circle: ConversationId,
    pub relay: RelayAddress,
    pub name: String,
    pub own_name: String,
    pub peer_name: String,
    pub verified: bool,
    /// The domain that they have proved, and until when to believe it.
    pub company: Option<(String, u64)>,
}

/// The same for a group.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct SharedGroup {
    pub id: ConversationId,
    pub relay: RelayAddress,
    /// What everyone calls it.
    pub title: String,
    /// What this person calls it.
    pub name: String,
    /// What they are called there.
    pub own_name: String,
}

/// The nickname of this person, or that there is none any more. See `nickname` in
/// schema_13.sql.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct SharedNickname {
    pub version: i64,
    pub holder: Identity,
    pub held: Option<(RelayAddress, Nickname, NameKey)>,
}

/// A message from before the recipient was in the chat.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct PastMessage {
    pub outgoing: bool,
    pub sender: Option<Identity>,
    pub note: bool,
    pub arrived: bool,
    pub time: u64,
    pub id: Option<MessageId>,
    /// As encoded by content.rs.
    pub content: Vec<u8>,
}

impl PastMessage {
    /// About how much room it takes.
    pub fn len(&self) -> usize {
        self.content.len() + 80
    }
}

/// Something done with a message from before the recipient was in the chat.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct PastAct {
    pub message: MessageId,
    /// As in the table `reactions`, which is the same on all the devices of a person.
    pub author: Vec<u8>,
    pub act: Act,
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) enum Sync {
    /// A new chat, or what has changed in one. The recipients answer with [`Sync::Enter`].
    Chat(SharedChat),
    /// The same for a group.
    Group(SharedGroup),
    /// The sender wants to be let into this group, with this key package.
    Enter(ConversationId, Vec<u8>),
    /// Messages of a chat for one device, from the newest to the oldest.
    Past(Identity, ConversationId, Vec<PastMessage>),
    /// The other side of a chat has written this only to the sender.
    Told(ConversationId, MessageId, Content),
    /// The sender has written this in a chat where the recipients are not.
    Said(ConversationId, MessageId, Content),
    /// Everything up to this message has been seen.
    Read(ConversationId, MessageId),
    /// What this person calls a chat.
    Name(ConversationId, String),
    /// What this person is called in a chat.
    OwnName(ConversationId, String),
    /// Whether the codes have been compared with someone.
    Verified(Identity, bool),
    Deleted(ConversationId),
    Blocked(ConversationId),
    /// The name, the picture and whether to send receipts.
    Profile(String, Vec<u8>, bool),
    /// A photo that could be opened once has been.
    Opened(ConversationId, MessageId),
    /// A call has been answered on the sender: the others can stop ringing.
    Answered(ConversationId, MessageId),
    /// How a call went.
    Called(ConversationId, MessageId, CallOutcome),
    /// A call that crossed another one, which has taken its place.
    Dropped(ConversationId, MessageId),
    Nickname(SharedNickname),
    /// A message has been deleted from the devices of this person.
    Removed(ConversationId, MessageId),
    /// What has been done with the messages of a chat, for one device: it comes after them.
    Acts(Identity, ConversationId, Vec<PastAct>),
    /// Until when not to tell of what arrives in a chat, in seconds since 1970.
    Muted(ConversationId, u64),
    /// How many seconds the next messages of a chat between two people last.
    Lasting(ConversationId, u32),
}

impl Sync {
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Writer(Vec::new());
        match self {
            Self::Chat(chat) => {
                out.about(0, &chat.id);
                out.bytes(chat.person.as_bytes());
                out.bytes(chat.circle.as_bytes());
                for text in [
                    &chat.relay.to_string(),
                    &chat.name,
                    &chat.own_name,
                    &chat.peer_name,
                ] {
                    out.bytes(text.as_bytes());
                }
                out.flag(chat.verified);
                out.flag(chat.company.is_some());
                if let Some((domain, believed)) = &chat.company {
                    out.bytes(domain.as_bytes());
                    out.number(*believed);
                }
            }
            Self::Group(group) => {
                out.about(1, &group.id);
                let relay = group.relay.to_string();
                for text in [&relay, &group.title, &group.name, &group.own_name] {
                    out.bytes(text.as_bytes());
                }
            }
            Self::Enter(id, key_package) => {
                out.about(2, id);
                out.bytes(key_package);
            }
            Self::Past(device, id, messages) => {
                out.about(3, id);
                out.bytes(device.as_bytes());
                for message in messages {
                    out.flag(message.outgoing);
                    out.optional(message.sender.as_ref().map(Identity::as_bytes));
                    out.flag(message.note);
                    out.flag(message.arrived);
                    out.number(message.time);
                    out.optional(
                        message
                            .id
                            .map(MessageId::to_bytes)
                            .as_ref()
                            .map(|id| &id[..]),
                    );
                    out.bytes(&message.content);
                }
            }
            Self::Told(id, message, content) => {
                out.message(4, id, *message);
                out.bytes(&content.encode());
            }
            Self::Said(id, message, content) => {
                out.message(5, id, *message);
                out.bytes(&content.encode());
            }
            Self::Read(id, message) => out.message(6, id, *message),
            Self::Name(id, name) => {
                out.about(7, id);
                out.bytes(name.as_bytes());
            }
            Self::OwnName(id, name) => {
                out.about(8, id);
                out.bytes(name.as_bytes());
            }
            Self::Verified(person, verified) => {
                out.byte(9);
                out.bytes(person.as_bytes());
                out.flag(*verified);
            }
            Self::Deleted(id) => out.about(10, id),
            Self::Blocked(id) => out.about(11, id),
            Self::Profile(name, picture, receipts) => {
                out.byte(12);
                out.bytes(name.as_bytes());
                out.bytes(picture);
                out.flag(*receipts);
            }
            Self::Opened(id, message) => out.message(13, id, *message),
            Self::Answered(id, message) => out.message(14, id, *message),
            Self::Called(id, message, outcome) => {
                out.message(15, id, *message);
                out.bytes(&Content::CallRecord(*outcome).encode());
            }
            Self::Dropped(id, message) => out.message(16, id, *message),
            Self::Nickname(shared) => {
                out.byte(17);
                out.number(shared.version.unsigned_abs());
                out.bytes(shared.holder.as_bytes());
                out.flag(shared.held.is_some());
                if let Some((relay, name, key)) = &shared.held {
                    out.bytes(relay.to_string().as_bytes());
                    out.bytes(name.as_str().as_bytes());
                    out.bytes(&key.to_bytes());
                }
            }
            Self::Removed(id, message) => out.message(18, id, *message),
            Self::Acts(device, id, acts) => {
                out.about(19, id);
                out.bytes(device.as_bytes());
                for past in acts {
                    out.bytes(&past.message.to_bytes());
                    out.bytes(&past.author);
                    out.bytes(&past.act.encode());
                }
            }
            Self::Muted(id, until) => {
                out.about(20, id);
                out.number(*until);
            }
            Self::Lasting(id, seconds) => {
                out.about(21, id);
                out.number((*seconds).into());
            }
        }
        out.0
    }

    /// Fails with [`Error::Unsupported`] for a kind added by a later version.
    pub fn decode(bytes: &[u8]) -> Result<Self> {
        let mut data = Reader(bytes);
        let sync = match data.byte()? {
            0 => Self::Chat(SharedChat {
                id: data.id()?,
                person: data.identity()?,
                circle: data.id()?,
                relay: data.text()?.parse()?,
                name: data.owned_text()?,
                own_name: data.owned_text()?,
                peer_name: data.owned_text()?,
                verified: data.flag()?,
                company: match data.flag()? {
                    true => Some((data.owned_text()?, data.number()?)),
                    false => None,
                },
            }),
            1 => Self::Group(SharedGroup {
                id: data.id()?,
                relay: data.text()?.parse()?,
                title: data.owned_text()?,
                name: data.owned_text()?,
                own_name: data.owned_text()?,
            }),
            2 => Self::Enter(data.id()?, data.bytes()?.to_vec()),
            3 => {
                let (id, device) = (data.id()?, data.identity()?);
                let mut messages = Vec::new();
                while !data.0.is_empty() {
                    messages.push(PastMessage {
                        outgoing: data.flag()?,
                        sender: data.optional()?.map(Identity::from_bytes),
                        note: data.flag()?,
                        arrived: data.flag()?,
                        time: data.number()?,
                        id: data.optional()?.map(read_id).transpose()?,
                        content: data.bytes()?.to_vec(),
                    });
                }
                Self::Past(device, id, messages)
            }
            4 => Self::Told(data.id()?, data.message()?, Content::decode(data.bytes()?)?),
            5 => Self::Said(data.id()?, data.message()?, Content::decode(data.bytes()?)?),
            6 => Self::Read(data.id()?, data.message()?),
            7 => Self::Name(data.id()?, data.owned_text()?),
            8 => Self::OwnName(data.id()?, data.owned_text()?),
            9 => Self::Verified(data.identity()?, data.flag()?),
            10 => Self::Deleted(data.id()?),
            11 => Self::Blocked(data.id()?),
            12 => Self::Profile(data.owned_text()?, data.bytes()?.to_vec(), data.flag()?),
            13 => Self::Opened(data.id()?, data.message()?),
            14 => Self::Answered(data.id()?, data.message()?),
            15 => {
                let (id, message) = (data.id()?, data.message()?);
                match Content::decode(data.bytes()?)? {
                    Content::CallRecord(outcome) => Self::Called(id, message, outcome),
                    _ => return Err(Error::Malformed),
                }
            }
            16 => Self::Dropped(data.id()?, data.message()?),
            17 => Self::Nickname(SharedNickname {
                version: data.number()?.try_into().map_err(|_| Error::Malformed)?,
                holder: data.identity()?,
                held: match data.flag()? {
                    true => {
                        let (relay, name) = (data.text()?.parse()?, data.text()?.parse()?);
                        let key = data.bytes()?.try_into().map_err(|_| Error::Malformed)?;
                        Some((relay, name, NameKey::from_bytes(key)))
                    }
                    false => None,
                },
            }),
            18 => Self::Removed(data.id()?, data.message()?),
            19 => {
                let (id, device) = (data.id()?, data.identity()?);
                let mut acts = Vec::new();
                while !data.0.is_empty() {
                    acts.push(PastAct {
                        message: data.message()?,
                        author: data.bytes()?.to_vec(),
                        act: Act::decode(data.bytes()?)?,
                    });
                }
                Self::Acts(device, id, acts)
            }
            20 => Self::Muted(data.id()?, data.number()?),
            21 => {
                let (id, seconds) = (data.id()?, data.number()?);
                Self::Lasting(id, seconds.try_into().map_err(|_| Error::Malformed)?)
            }
            _ => return Err(Error::Unsupported),
        };
        data.end()?;
        Ok(sync)
    }
}

fn read_id(bytes: &[u8]) -> Result<MessageId> {
    let bytes = bytes.try_into().map_err(|_| Error::Malformed)?;
    Ok(MessageId::from_bytes(bytes))
}

/// Whatever has no fixed length is preceded by it, as a big-endian `u32`.
struct Writer(Vec<u8>);

impl Writer {
    fn byte(&mut self, byte: u8) {
        self.0.push(byte);
    }

    fn flag(&mut self, flag: bool) {
        self.byte(u8::from(flag));
    }

    fn number(&mut self, number: u64) {
        self.0.extend(number.to_be_bytes());
    }

    fn bytes(&mut self, bytes: &[u8]) {
        let length = u32::try_from(bytes.len()).expect("it fits in an envelope");
        self.0.extend(length.to_be_bytes());
        self.0.extend(bytes);
    }

    fn optional(&mut self, bytes: Option<&[u8]>) {
        self.flag(bytes.is_some());
        if let Some(bytes) = bytes {
            self.bytes(bytes);
        }
    }

    fn about(&mut self, kind: u8, id: &ConversationId) {
        self.byte(kind);
        self.bytes(id.as_bytes());
    }

    fn message(&mut self, kind: u8, id: &ConversationId, message: MessageId) {
        self.about(kind, id);
        self.bytes(&message.to_bytes());
    }
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn byte(&mut self) -> Result<u8> {
        let (&byte, rest) = self.0.split_first().ok_or(Error::Malformed)?;
        self.0 = rest;
        Ok(byte)
    }

    fn flag(&mut self) -> Result<bool> {
        match self.byte()? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(Error::Malformed),
        }
    }

    fn number(&mut self) -> Result<u64> {
        let (number, rest) = self.0.split_first_chunk().ok_or(Error::Malformed)?;
        self.0 = rest;
        Ok(u64::from_be_bytes(*number))
    }

    fn bytes(&mut self) -> Result<&'a [u8]> {
        let (length, rest) = self.0.split_first_chunk().ok_or(Error::Malformed)?;
        let length = usize::try_from(u32::from_be_bytes(*length)).map_err(|_| Error::Malformed)?;
        let (bytes, rest) = rest.split_at_checked(length).ok_or(Error::Malformed)?;
        self.0 = rest;
        Ok(bytes)
    }

    fn optional(&mut self) -> Result<Option<&'a [u8]>> {
        match self.flag()? {
            true => self.bytes().map(Some),
            false => Ok(None),
        }
    }

    fn text(&mut self) -> Result<&'a str> {
        std::str::from_utf8(self.bytes()?).map_err(|_| Error::Malformed)
    }

    fn owned_text(&mut self) -> Result<String> {
        self.text().map(str::to_owned)
    }

    fn id(&mut self) -> Result<ConversationId> {
        Ok(ConversationId::from_bytes(self.bytes()?.to_vec()))
    }

    fn identity(&mut self) -> Result<Identity> {
        Ok(Identity::from_bytes(self.bytes()?))
    }

    fn message(&mut self) -> Result<MessageId> {
        read_id(self.bytes()?)
    }

    fn end(&self) -> Result<()> {
        match self.0 {
            [] => Ok(()),
            _ => Err(Error::Malformed),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mailbox::Mailbox;

    #[test]
    fn everything_survives_the_journey() {
        let id = |byte| ConversationId::from_bytes(vec![byte; 16]);
        let who = |byte| Identity::from_bytes(&[byte; 32]);
        let message = MessageId::from_bytes([7; 16]);
        let relay = RelayAddress::new([1; 32], "relay.example").unwrap();
        let past = |sender: Option<u8>, id| PastMessage {
            outgoing: sender == Some(1),
            sender: sender.map(who),
            note: false,
            arrived: true,
            time: 1_700_000_000,
            id,
            content: Content::Text("ciao".into()).encode(),
        };
        let all = [
            Sync::Chat(SharedChat {
                id: id(1),
                person: who(2),
                circle: id(3),
                relay: relay.clone(),
                name: "Bruno".into(),
                own_name: String::new(),
                peer_name: "Bru".into(),
                verified: true,
                company: Some(("example.com".into(), 5)),
            }),
            Sync::Group(SharedGroup {
                id: id(1),
                relay: relay.clone(),
                title: "Gita".into(),
                name: String::new(),
                own_name: "Anna".into(),
            }),
            Sync::Enter(id(1), vec![1, 2, 3]),
            Sync::Past(
                who(1),
                id(1),
                vec![past(None, None), past(Some(1), Some(message))],
            ),
            Sync::Told(id(1), message, Content::Closed),
            Sync::Said(id(1), message, Content::Text("ciao".into())),
            Sync::Read(id(1), message),
            Sync::Name(id(1), "Bruno".into()),
            Sync::OwnName(id(1), "Anna".into()),
            Sync::Verified(who(1), false),
            Sync::Deleted(id(1)),
            Sync::Blocked(id(1)),
            Sync::Profile("Anna".into(), vec![1, 2], true),
            Sync::Opened(id(1), message),
            Sync::Answered(id(1), message),
            Sync::Called(id(1), message, CallOutcome::Answered(3)),
            Sync::Dropped(id(1), message),
            Sync::Nickname(SharedNickname {
                version: 3,
                holder: who(1),
                held: Some((
                    relay.clone(),
                    "ann".parse().unwrap(),
                    NameKey::from_bytes([4; 16]),
                )),
            }),
            Sync::Nickname(SharedNickname {
                version: 4,
                holder: who(2),
                held: None,
            }),
            Sync::Removed(id(1), message),
            Sync::Acts(
                who(1),
                id(1),
                vec![PastAct {
                    message,
                    author: vec![0],
                    act: Act::React("👍".into()),
                }],
            ),
            Sync::Muted(id(1), u64::MAX),
        ];
        for sync in all {
            let bytes = sync.encode();
            assert!(Sync::decode(&bytes).unwrap() == sync);
            // Cut short, or with something after it, it is refused and nothing breaks.
            for length in 0..bytes.len() {
                let cut = Sync::decode(&bytes[..length]);
                assert!(cut.is_err() || matches!(sync, Sync::Past(..) | Sync::Acts(..)));
            }
            assert!(Sync::decode(&[&bytes[..], &[0]].concat()).is_err());
        }
        assert!(matches!(Sync::decode(&[99]), Err(Error::Unsupported)));

        let destination = Mailbox::new(&relay).unwrap().destination().unwrap();
        for message in [
            Linking::Hello(who(1), destination, "PC".into()),
            Linking::Approved([5; SIGNATURE_LEN], id(1)),
            Linking::Key(vec![1, 2]),
        ] {
            assert!(Linking::decode(&message.encode()).unwrap() == message);
        }
    }
}
