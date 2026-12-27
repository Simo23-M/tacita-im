//! What the app can call. `lib/src/rust` is generated from this file:
//! run `flutter_rust_bridge_codegen generate` in `app` after changing it.

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

use flutter_rust_bridge::frb;
use tacita_core::address::{QueueId, RelayAddress};
use tacita_core::client::{self, Client, Event};
use tacita_core::content::Content;
use tacita_core::device::Identity;
use tacita_core::invite::Invite;
use tacita_core::store::{Secret, Store};
use tacita_net::messenger::{self, Messenger, Update};
use tacita_net::relay;
use tacita_qr::Code;

use crate::frb_generated::StreamSink;
use crate::updates::{Updates, lock};

/// What went wrong, in the terms of someone using the app.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Problem {
    InvalidRelay,
    InvalidInvite,
    /// The invite is for people on another relay (ADR 0007).
    OtherRelay,
    RelayUnreachable,
    /// It is there but refuses for now: too many requests, or no space.
    RelayBusy,
    /// Something else is answering in the relay's place.
    WrongRelay,
    MessageTooLong,
    /// The other side has deleted the chat.
    ChatClosed,
    /// The key does not open the database.
    Locked,
    /// Written by a later version of the app.
    NewerDatabase,
    /// This device could not save or read, for example because its disk is full.
    Storage,
}

/// Something changed: read again what is on the screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppUpdate {
    /// Chats or messages.
    Chats,
    Online,
    Offline,
    /// Offline because something else answers in the relay's place.
    WrongRelay,
    /// A message could not be saved. It stays on the relay and is tried again.
    NotSaved,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChatState {
    /// Nobody has used the invite yet.
    Invited,
    /// The other side is still telling us where to write.
    Connecting,
    Ready,
    /// The other side has deleted it. It can only be read.
    Closed,
}

pub struct ChatSummary {
    /// Identifies the chat on this device.
    pub id: String,
    /// What this device's owner calls the other person, or empty. Only they see it.
    pub name: String,
    /// How the other person introduces themselves, or empty. Nobody has checked it.
    pub their_name: String,
    /// What the other person sees, or empty.
    pub your_name: String,
    pub state: ChatState,
    /// How many messages nobody has looked at yet.
    pub unread: u32,
    pub last: Option<ChatMessage>,
}

pub struct ChatMessage {
    pub text: String,
    pub outgoing: bool,
    /// Not yet with the relay.
    pub waiting: bool,
    /// Seconds since 1970, by this device's clock.
    pub time: i64,
}

/// What two people compare to be sure that nobody is between them.
pub struct SafetyCodes {
    pub yours: String,
    pub theirs: String,
}

/// A QR code to draw: `size` rows of `size` squares. Leave a border as wide as
/// `border` squares around it.
pub struct QrCode {
    pub size: u32,
    pub border: u32,
    /// Row by row: 1 is dark, 0 is light.
    pub squares: Vec<u8>,
}

/// The running messenger. The app has one, open as long as it runs.
#[frb(opaque)]
pub struct Tacita {
    messenger: Messenger,
    updates: Arc<Mutex<Updates>>,
}

impl Tacita {
    /// Opens the database at `path`, creating it if missing. `key` is 32 random
    /// bytes kept by the system.
    pub fn open(path: String, key: Vec<u8>) -> Result<Tacita, Problem> {
        let key = key.try_into().map_err(|_| Problem::Locked)?;
        let store = Store::open(Path::new(&path), &Secret::Key(key)).map_err(from_core)?;
        let client = Client::open(store).map_err(from_core)?;
        let updates = Arc::new(Mutex::new(Updates::default()));
        let sender = updates.clone();
        let messenger = Messenger::start(client, move |update| {
            lock(&sender).send(match update {
                Update::Received(Event::Refused(_)) => return,
                Update::Received(_) | Update::Sent => AppUpdate::Chats,
                Update::Online => AppUpdate::Online,
                Update::Offline(relay::Error::WrongKey) => AppUpdate::WrongRelay,
                Update::Offline(_) => AppUpdate::Offline,
                Update::NotSaved(_) => AppUpdate::NotSaved,
            });
        });
        Ok(Tacita {
            messenger: messenger.map_err(from_messenger)?,
            updates,
        })
    }

    /// Listen once. The first update comes at once: read everything when it arrives,
    /// and no change is missed.
    pub fn updates(&self, sink: StreamSink<AppUpdate>) {
        lock(&self.updates).listen(sink);
    }

    /// The most recent first.
    pub fn chats(&self) -> Result<Vec<ChatSummary>, Problem> {
        let mut chats = self.with_client(Client::chats)?;
        // Those without messages go first: they were just created.
        chats.reverse();
        chats.sort_by_key(|chat| {
            let time = chat.last.as_ref().map(|message| message.time);
            std::cmp::Reverse(time.unwrap_or(SystemTime::now()))
        });
        Ok(chats.into_iter().map(summary).collect())
    }

    /// The last `limit` messages, the most recent first.
    pub fn messages(&self, chat: String, limit: u32) -> Result<Vec<ChatMessage>, Problem> {
        let Some(conversation) = self.find(&chat)?.conversation else {
            return Ok(Vec::new());
        };
        let history = self.with_client(|client| client.history(&conversation, limit))?;
        Ok(history.into_iter().rev().filter_map(message).collect())
    }

    pub fn send(&self, chat: String, text: String) -> Result<(), Problem> {
        let conversation = self.find(&chat)?.conversation.ok_or(Problem::Storage)?;
        self.messenger
            .send(&conversation, &text)
            .map_err(from_messenger)
    }

    /// The relay used last, to propose it again.
    pub fn last_relay(&self) -> Result<Option<String>, Problem> {
        let last = self.with_client(Client::mailboxes)?.pop();
        Ok(last.map(|mailbox| mailbox.address().relay().to_string()))
    }

    /// The name used last to introduce oneself, to propose it again.
    pub fn last_name(&self) -> Result<Option<String>, Problem> {
        let chats = self.with_client(Client::chats)?.into_iter();
        let mut names = chats.map(|chat| chat.own_name).rev();
        Ok(names.find(|name| !name.is_empty()))
    }

    /// Creates a chat and the invite for it. The other person will see `your_name`, and
    /// never `name`, which is for this device's owner. Returns the chat's id.
    pub fn invite(
        &self,
        name: String,
        your_name: String,
        relay: String,
    ) -> Result<String, Problem> {
        let relay: RelayAddress = relay.trim().parse().map_err(|_| Problem::InvalidRelay)?;
        let invite = self.messenger.invite(&relay).map_err(from_messenger)?;
        let queue = invite.destination.address().queue();
        self.with_client(|client| client.rename(queue, name.trim()))?;
        self.introduce_on(queue, &your_name)?;
        Ok(hex(&queue.to_bytes()))
    }

    /// The text to send to the person invited, until they use it.
    pub fn invite_text(&self, chat: String) -> Result<Option<String>, Problem> {
        let invites = self.with_client(Client::invites)?;
        Ok(invites
            .into_iter()
            .find(|invite| hex(&invite.destination.address().queue().to_bytes()) == chat)
            .map(|invite| invite.to_string()))
    }

    /// The same invite as [`Tacita::invite_text`], for a camera.
    pub fn invite_qr(&self, chat: String) -> Result<Option<QrCode>, Problem> {
        let code = self.invite_text(chat)?.and_then(|text| Code::new(&text));
        Ok(code.map(|code| QrCode {
            size: code.size() as u32,
            border: tacita_qr::BORDER as u32,
            squares: code.squares().iter().copied().map(u8::from).collect(),
        }))
    }

    /// Looks for a QR code in a camera image and returns its text. `luma` holds one
    /// brightness byte per pixel, in rows that start every `stride` bytes.
    pub fn scan(&self, luma: Vec<u8>, width: u32, height: u32, stride: u32) -> Option<String> {
        tacita_qr::read(&luma, width as usize, height as usize, stride as usize)
    }

    /// The host that will see this device's IP address if the invite is accepted.
    pub fn invite_host(&self, invite: String) -> Result<String, Problem> {
        let invite = parse_invite(&invite)?;
        Ok(invite.destination.address().relay().host().to_owned())
    }

    /// Accepts an invite and receives on its relay. Show [`Tacita::invite_host`]
    /// first. The other person will see `your_name`. Returns the chat's id.
    pub fn accept(&self, your_name: String, invite: String) -> Result<String, Problem> {
        let invite = parse_invite(&invite)?;
        let relay = invite.destination.address().relay();
        let queue = self
            .messenger
            .accept(&invite, relay)
            .map_err(from_messenger)?;
        self.introduce_on(queue, &your_name)?;
        Ok(hex(&queue.to_bytes()))
    }

    /// Call it when every message of a chat has been on the screen.
    pub fn mark_read(&self, chat: String) -> Result<(), Problem> {
        let queue = self.find(&chat)?.queue;
        self.with_client(|client| client.mark_read(queue))
    }

    /// Changes what this device's owner calls the other person.
    pub fn rename(&self, chat: String, name: String) -> Result<(), Problem> {
        let queue = self.find(&chat)?.queue;
        self.with_client(|client| client.rename(queue, name.trim()))
    }

    /// Changes what the other person sees.
    pub fn introduce(&self, chat: String, your_name: String) -> Result<(), Problem> {
        self.introduce_on(self.find(&chat)?.queue, &your_name)
    }

    /// Deletes a chat, or an invite, with its messages. The relay and the other person
    /// are told as soon as possible.
    pub fn delete_chat(&self, chat: String) -> Result<(), Problem> {
        let queue = self.find(&chat)?.queue;
        self.messenger.delete_chat(queue).map_err(from_messenger)
    }

    /// Missing until someone has joined.
    pub fn codes(&self, chat: String) -> Result<Option<SafetyCodes>, Problem> {
        let Some(conversation) = self.find(&chat)?.conversation else {
            return Ok(None);
        };
        let yours = self.with_client(Client::identity)?;
        let theirs = self.with_client(|client| client.peer(&conversation))?;
        Ok(Some(SafetyCodes {
            yours: code(&yours),
            theirs: code(&theirs),
        }))
    }

    /// Looks for messages right now. Call it when the app returns to the screen.
    pub fn refresh(&self) -> Result<(), Problem> {
        self.messenger.refresh().map_err(from_messenger)
    }

    /// Tell when the app leaves the screen (`true`) and when it returns (`false`), so
    /// that in the background it uses the battery sparingly.
    pub fn set_idle(&self, idle: bool) -> Result<(), Problem> {
        self.messenger.set_idle(idle).map_err(from_messenger)
    }

    fn introduce_on(&self, queue: QueueId, name: &str) -> Result<(), Problem> {
        self.messenger
            .introduce(queue, name)
            .map_err(from_messenger)
    }

    fn with_client<T>(
        &self,
        work: impl FnOnce(&mut Client) -> tacita_core::Result<T>,
    ) -> Result<T, Problem> {
        self.messenger.with_client(work).map_err(from_messenger)
    }

    fn find(&self, chat: &str) -> Result<client::Chat, Problem> {
        let mut chats = self.with_client(Client::chats)?.into_iter();
        chats
            .find(|candidate| hex(&candidate.queue.to_bytes()) == chat)
            .ok_or(Problem::Storage)
    }
}

fn summary(chat: client::Chat) -> ChatSummary {
    ChatSummary {
        id: hex(&chat.queue.to_bytes()),
        name: chat.name,
        their_name: chat.peer_name,
        your_name: chat.own_name,
        state: match (&chat.conversation, chat.connected) {
            _ if chat.closed => ChatState::Closed,
            (None, _) => ChatState::Invited,
            (Some(_), false) => ChatState::Connecting,
            (Some(_), true) => ChatState::Ready,
        },
        unread: chat.unread,
        last: chat.last.and_then(message),
    }
}

/// `None` for content that this version of the app cannot show.
fn message(message: client::Message) -> Option<ChatMessage> {
    let Content::Text(text) = message.content else {
        return None;
    };
    let time = message.time.duration_since(SystemTime::UNIX_EPOCH);
    Some(ChatMessage {
        text,
        outgoing: message.outgoing,
        waiting: message.waiting,
        time: i64::try_from(time.unwrap_or_default().as_secs()).unwrap_or(i64::MAX),
    })
}

/// Chat apps may break a long text into lines.
fn parse_invite(text: &str) -> Result<Invite, Problem> {
    let text: String = text.split_whitespace().collect();
    text.parse().map_err(|_| Problem::InvalidInvite)
}

fn code(identity: &Identity) -> String {
    let groups: Vec<_> = identity.as_bytes().chunks(4).map(hex).collect();
    groups.join(" ")
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn from_messenger(error: messenger::Error) -> Problem {
    match error {
        messenger::Error::Core(error) => from_core(error),
        messenger::Error::Relay(relay::Error::WrongKey) => Problem::WrongRelay,
        messenger::Error::Relay(error) if error.is_refusal() => Problem::RelayBusy,
        messenger::Error::Relay(_) => Problem::RelayUnreachable,
        messenger::Error::Closed => Problem::Storage,
    }
}

fn from_core(error: tacita_core::Error) -> Problem {
    use tacita_core::Error;
    match error {
        Error::InvalidAddress | Error::Malformed | Error::Rejected | Error::WrongIdentity => {
            Problem::InvalidInvite
        }
        Error::OtherRelay => Problem::OtherRelay,
        Error::Closed => Problem::ChatClosed,
        Error::TooLong => Problem::MessageTooLong,
        Error::WrongKey => Problem::Locked,
        Error::NewerDatabase => Problem::NewerDatabase,
        _ => Problem::Storage,
    }
}
