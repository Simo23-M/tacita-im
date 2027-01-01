//! What the app can call. `lib/src/rust` is generated from this file:
//! run `flutter_rust_bridge_codegen generate` in `app` after changing it.

use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::num::NonZeroU32;
use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock, PoisonError, Weak};
use std::time::{Duration, SystemTime};

use flutter_rust_bridge::frb;
use tacita_browser as browser;
use tacita_core::address::{QueueId, RelayAddress};
use tacita_core::backup::BackupKey;
use tacita_core::client::acts;
use tacita_core::client::files::{self, Manner};
use tacita_core::client::groups::{Group, GroupChange, Person};
use tacita_core::client::lock::{Answer, Lock};
use tacita_core::client::nickname::{OwnNickname, User};
use tacita_core::client::recovery::Recovery;
use tacita_core::client::stickers::MAX_STICKER;
use tacita_core::client::{self, Client, Event};
use tacita_core::client::{place, wallpaper};
use tacita_core::content::{self, Content, MessageId, Note, clean_name};
use tacita_core::device::{ConversationId, Identity};
use tacita_core::domain::{Domain, record_value};
use tacita_core::extras::Extras;
use tacita_core::invite::{Code, Invite, PublicId};
use tacita_core::media::{self, Viewing};
use tacita_core::nickname::Nickname;
use tacita_core::poll::{self, Choices};
use tacita_core::store::{Secret, Store};
use tacita_media::{Frames, Size};
use tacita_net::browser::{self as link, BrowserLink};
use tacita_net::call::{Ending, Phase};
use tacita_net::group_call::{self, Attendee};
use tacita_net::messenger::{self, CallStatus, Messenger, Update};
use tacita_net::{dns, relay};

use crate::frb_generated::StreamSink;
use crate::updates::{Updates, lock};
use crate::{picture, sound, troubles};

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
    /// It must be updated before it can be used for groups or files.
    OldRelay,
    MessageTooLong,
    FileTooLarge,
    /// Broken, or of a kind that is not known.
    BadPicture,
    /// There is nothing in the document.
    EmptyFile,
    /// Not on this device, or no longer.
    NoFile,
    /// The message is from before messages could be answered.
    CannotAnswer,
    /// Those who have read the message count on what it says.
    TooLate,
    /// The other side has deleted the chat.
    ChatClosed,
    /// Only an administrator can do it.
    NotAdmin,
    /// Already in the group, or still there as a deleted member.
    AlreadyInGroup,
    GroupFull,
    /// The only administrator must first choose another.
    LastAdmin,
    /// The page of a relay that this device does not use, and that would see its address.
    UnknownRelay,
    /// Not a web domain.
    InvalidDomain,
    /// The domain does not name this device, or not yet.
    NoRecord,
    /// The domain does not sign its records with DNSSEC.
    NotSigned,
    /// No DNS server answers.
    DnsUnreachable,
    /// A company must wait for the other person to write.
    MustWait,
    /// Someone in the group has a version of the app that is too old for this.
    OldMembers,
    /// The code that opens the app has from 4 to 32 digits.
    InvalidCode,
    /// There is already a chat with this person, or a request to them.
    AlreadyTalking,
    /// Companies cannot be in groups.
    NoCompanies,
    /// This chat cannot have calls.
    NoCalls,
    /// There is already a call.
    InCall,
    /// Someone else has this nickname on that relay.
    NicknameTaken,
    /// Too short, too long, or with characters that a nickname cannot have.
    InvalidNickname,
    /// Too short, too long, or with a mistake.
    InvalidRecovery,
    /// Of a user who was deleted, or not the last one made, or for another global relay.
    UnknownRecovery,
    /// There is no user on the global relay.
    NoUser,
    /// Only the first device of a person adds and removes the others.
    NotFirstDevice,
    TooManyDevices,
    /// It has chats already, so it cannot become the device of someone else.
    DeviceInUse,
    /// The key does not open the database.
    Locked,
    /// Written by a later version of the app.
    NewerDatabase,
    /// The key is not of this copy of the chats, or the file is something else.
    WrongBackupKey,
    /// Something is missing in this copy of the chats.
    DamagedBackup,
    /// This copy of the chats was made by a later version of the app.
    NewerBackup,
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
    /// The call: see [`Tacita::current_call`].
    Call,
    /// The first device has removed this one: nothing here should remain.
    Unlinked,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BrowserNews {
    /// The page is there, also again. What it was not told is lost.
    Linked,
    /// With a message from it.
    Message,
    /// It cannot be reached, but may come back.
    Away,
    /// This device has closed it, as after all of the next ones.
    Closed,
    /// The page was not there for too long.
    Gone,
    /// It has lasted enough.
    Expired,
    /// The relay cannot be used, and the problem says why.
    Failed,
}

/// Whether this person exists for the others. See ADR 0041.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UserState {
    /// This app has no global relay, and nicknames are for those who want one.
    Unneeded,
    /// They must first take a nickname with [`Tacita::take_nickname`], or have the one of
    /// before back with [`Tacita::recover`].
    Missing,
    Registered,
    /// They are on another device now, with their recovery key. This one can only be read.
    Moved,
}

/// Whether this person could come back after losing every device. See ADR 0042.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecoveryState {
    /// Not for this device: there is no user, or it is not the first of the person.
    Unavailable,
    /// There is no key.
    Missing,
    Ready,
}

/// Where people register.
pub struct GlobalRelay {
    /// `None` if there is none.
    pub address: Option<String>,
    /// It came with the app, and nobody can choose another.
    pub fixed: bool,
}

/// The nickname of this person. See ADR 0040.
pub struct NicknameInfo {
    /// Without the `@`. `None` if there is none.
    pub name: Option<String>,
    /// The relay where it is, or where a new one has to be. `None` if one can choose.
    pub host: Option<String>,
    /// Whether this is the device that receives the requests.
    pub here: bool,
    /// Whether someone else has it now.
    pub lost: bool,
}

pub struct SearchResult {
    /// What was looked for, in the only way a nickname is written.
    pub name: String,
    /// At most one for each relay.
    pub found: Vec<FoundPerson>,
    /// The relays that could not be asked.
    pub silent: Vec<SilentRelay>,
}

pub struct FoundPerson {
    pub host: String,
    /// To pass to [`Tacita::request`].
    pub code: String,
    /// Whether it is this person.
    pub own: bool,
    /// The chat with them, or the request, if there is one.
    pub chat: Option<String>,
}

pub struct SilentRelay {
    pub host: String,
    pub problem: Problem,
}

/// From the browser that shows the chats of this device. See ADR 0033.
pub struct BrowserEvent {
    pub news: BrowserNews,
    pub message: Vec<u8>,
    pub problem: Option<Problem>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChatState {
    /// Nobody has used the invite yet.
    Invited,
    /// They have not accepted the request yet.
    Asked,
    /// The other side is still telling us where to write.
    Connecting,
    Ready,
    /// The other side has deleted it. It can only be read.
    Closed,
}

/// Where a chat is in the list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    Listed,
    Pinned,
    Archived,
}

/// What is behind the messages of a chat. One of the two is there.
pub struct Wallpaper {
    /// The name of one that comes with the app.
    pub design: Option<String>,
    /// Which photo it is. It changes with the photo: see [`Tacita::wallpaper_photo`].
    pub photo: Option<String>,
}

/// A message found by what it says.
pub struct FoundMessage {
    pub chat: String,
    pub message: ChatMessage,
}

/// How many chats have come back from a copy, and how many were already here.
pub struct Restored {
    pub chats: u32,
    pub present: u32,
}

/// What others have edited in a chat after this person had read it.
pub struct Revised {
    pub count: u32,
    /// The number of the latest of those messages.
    pub last: i64,
}

pub struct ChatSummary {
    /// Identifies the chat on this device.
    pub id: String,
    /// Whether it is a group. Then `name` is the group's, the same for everyone.
    pub group: bool,
    /// What this device's owner calls the other person, or empty. Only they see it.
    pub name: String,
    /// How the other person introduces themselves, or empty. Nobody has checked it.
    pub their_name: String,
    /// What the other person sees, or empty.
    pub your_name: String,
    /// Whether this device's owner has compared the codes with the other person.
    pub verified: bool,
    /// Set if the other side is a company.
    pub company: Option<Company>,
    pub state: ChatState,
    /// Closed by this device's owner, and not by the other side.
    pub blocked: bool,
    /// This device is a company's, and can write only after the other side does.
    pub must_wait: bool,
    /// Which picture of the other person to show, if there is one. It changes with the
    /// picture: see [`Tacita::chat_picture`].
    pub picture: Option<String>,
    /// How many messages nobody has looked at yet.
    pub unread: u32,
    /// Whether anything has come from the other person. If not, someone else may have used
    /// the invite before.
    pub answered: bool,
    /// Until when not to tell of what arrives, in seconds since 1970, if it is muted.
    pub muted_until: Option<i64>,
    /// How many seconds the messages written now last, or zero for ever.
    pub lasting: u32,
    pub place: Place,
    /// What this device's owner sees behind the messages, if anything.
    pub wallpaper: Option<Wallpaper>,
    /// Whether something not yet looked at mentions this device's owner.
    pub mentioned: bool,
    /// Set until [`Tacita::mark_read`].
    pub revised: Option<Revised>,
    /// It comes from a copy, and can only be read.
    pub restored: bool,
    pub last: Option<ChatMessage>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CallPhase {
    /// Looking for the other person's phone.
    Reaching,
    Ringing,
    Talking,
    /// The others are ways to end.
    HungUp,
    Unanswered,
    Declined,
    Busy,
    /// The network was missing for too long.
    Lost,
    /// See `problem`.
    Failed,
    /// Answered or declined on another device of this device's owner.
    Elsewhere,
}

/// Runs before anything else.
#[frb(init)]
pub fn prepare() {
    troubles::listen();
}

/// Where the core has stopped by mistake since the app started, if ever. Nothing about what
/// it was doing.
#[frb(sync)]
pub fn core_troubles() -> Vec<String> {
    troubles::all()
}

/// The call of this moment, or the last one if it has ended.
pub struct CallInfo {
    pub chat: String,
    pub outgoing: bool,
    pub phase: CallPhase,
    /// The other side has not been heard for a while.
    pub weak: bool,
    /// How long they have been talking, in seconds.
    pub talked: u32,
    /// The other person's camera is on. While it rings, it will be.
    pub films: bool,
    /// The other app can receive pictures. Known only while talking, and not in a group.
    pub sees: bool,
    /// Who else is in the call, if it is of a group.
    pub people: Option<Vec<CallPerson>>,
    /// Why this device cannot film now, in a group.
    pub no_camera: Option<NoCamera>,
    /// Why it could not start.
    pub problem: Option<Problem>,
}

/// Someone who takes part in the call of a group.
pub struct CallPerson {
    /// As in [`Tacita::speaking`].
    pub id: String,
    pub name: String,
    pub muted: bool,
    /// Their camera is on.
    pub films: bool,
    /// It is on the screen, but this network is too slow for it now.
    pub paused: bool,
}

/// Why nobody can see this device's camera.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoCamera {
    /// Too many others are on.
    TooMany,
    /// The relay must be updated.
    OldRelay,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CallOutcome {
    Unanswered,
    Declined,
    Busy,
    Answered,
}

/// A call of a group in the history.
pub struct PastGroupCall {
    /// Nobody is there any more. Until then one can still enter.
    pub over: bool,
    /// How long this device took part, in seconds. Zero if never.
    pub talked: u32,
}

/// A call in the history.
pub struct PastCall {
    pub outcome: CallOutcome,
    /// How long it lasted, in seconds.
    pub talked: u32,
}

/// Someone who has written to this device's public id.
pub struct ContactRequest {
    /// To pass to the methods that answer.
    pub id: i64,
    /// How they introduce themselves, or empty. Nobody has checked it.
    pub name: String,
    pub text: String,
    /// Seconds since 1970, by this device's clock.
    pub time: i64,
    /// Whether this device's owner has already looked at it.
    pub seen: bool,
}

/// What is known of an invite, or of a public id, before using it.
pub struct CodeInfo {
    /// The host that will see this device's IP address.
    pub host: String,
    pub kind: CodeKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CodeKind {
    /// For [`Tacita::accept`].
    Invite,
    /// For [`Tacita::request`].
    PublicId,
    /// For [`Tacita::link_to`]: it is shown by a device of the same person.
    Device,
}

/// One of the devices of this device's owner.
pub struct OwnDevice {
    /// To pass to [`Tacita::unlink_device`].
    pub id: String,
    pub name: String,
    /// Whether it is the one that adds and removes the others.
    pub first: bool,
    /// Whether it is this one.
    pub this: bool,
}

/// What the first device shows to let another one in.
pub struct DeviceCode {
    pub text: String,
    pub qr: Option<QrCode>,
}

/// A device that has read the code and waits for a yes.
pub struct NewDevice {
    /// To pass to the methods that answer.
    pub id: i64,
    /// What it says it is called.
    pub name: String,
    /// The same must be on its screen.
    pub digits: String,
    /// It has had a yes, and is entering.
    pub approved: bool,
}

/// When the app locks, and what opens it besides a code.
pub struct AppLock {
    /// After how many seconds without its owner. Zero as soon as they leave.
    pub after: u32,
    /// Whether it is enough that the system recognises them, for example by a fingerprint.
    pub system: bool,
}

impl From<AppLock> for Lock {
    fn from(lock: AppLock) -> Self {
        Self {
            after: Duration::from_secs(lock.after.into()),
            system: lock.system,
        }
    }
}

/// What the app answers to a code.
pub struct CodeAnswer {
    pub right: bool,
    /// Too many were wrong: until when none is looked at, in seconds since 1970.
    pub wait_until: Option<i64>,
}

pub struct Company {
    /// Checked, unlike the name.
    pub domain: String,
    /// Whether it was checked recently. If not, the domain may have changed hands.
    pub proven: bool,
}

/// What the owner of a domain must publish in the DNS.
pub struct DnsRecord {
    pub name: String,
    pub value: String,
}

/// How this device's owner presents themselves in new chats, and in those with this name.
pub struct Profile {
    /// May be empty.
    pub name: String,
    /// A JPEG, or empty. Nobody sees it without a name.
    pub picture: Vec<u8>,
    /// Whether to tell the others that their messages have arrived.
    pub receipts: bool,
}

/// A relay to propose for new chats.
pub struct KnownRelay {
    /// To pass to the methods that need a relay.
    pub address: String,
    pub host: String,
    /// How many chats of this device are there.
    pub chats: u32,
    /// Whether it is the one where people register. It cannot be removed.
    pub global: bool,
}

/// The message that another one answers.
pub struct Quote {
    /// As in [`ChatMessage::number`]. `None` if this device no longer has it: then the rest
    /// says nothing.
    pub number: Option<i64>,
    /// As in [`ChatMessage::author`].
    pub author: Option<String>,
    pub outgoing: bool,
    /// With a file, what is written below it.
    pub text: String,
    pub file: Option<FileKind>,
    /// It could be opened only once.
    pub once: bool,
}

/// The people who have put the same emoji on a message.
pub struct Reaction {
    pub emoji: String,
    pub count: u32,
    /// Whether this device's owner is one of them.
    pub yours: bool,
    /// In a group, who the others are.
    pub people: Vec<String>,
}

/// The answers to a question. The question is [`ChatMessage::text`].
pub struct Poll {
    pub options: Vec<PollOption>,
    /// Whether each person can choose more than one.
    pub multiple: bool,
    /// How many have chosen something.
    pub voters: u32,
}

pub struct PollOption {
    pub text: String,
    /// How many have chosen it.
    pub count: u32,
    /// Whether this device's owner has.
    pub yours: bool,
    /// In a group, who the others are.
    pub people: Vec<String>,
}

pub struct ChatMessage {
    /// Identifies it on this device. Negative if it waits for the other person to join.
    pub number: i64,
    /// Whether the others know it by a name, so that it can be answered and all the rest.
    pub known: bool,
    /// What it answers.
    pub quote: Option<Quote>,
    /// Empty for events and invites. With a file, what the sender wrote below it.
    pub text: String,
    /// In a group, who wrote it. `None` for this device's owner and between two people.
    pub author: Option<String>,
    /// Something that happened in the group, instead of a message.
    pub event: Option<GroupEvent>,
    /// An invite to a group, instead of a message.
    pub invite: Option<GroupInvite>,
    pub file: Option<ChatFile>,
    /// The message is a question, and these are the answers to choose from.
    pub poll: Option<Poll>,
    /// It was a photo that could be opened once, and this is all that remains of it.
    pub spent: bool,
    /// It comes from a later version of the app, and this one cannot show it.
    pub later: bool,
    /// Its author has deleted it, and this is all that remains.
    pub deleted: bool,
    /// Its author has changed it.
    pub edited: bool,
    /// Until when it can be edited, in seconds since 1970. `None` if it never could.
    pub editable_until: Option<i64>,
    /// Whoever sent it had received it in another chat.
    pub forwarded: bool,
    /// The names that follow a `@` in the text and are of members of the group.
    pub mentions: Vec<String>,
    /// Whether one of them is this device's owner.
    pub mentions_you: bool,
    /// How many seconds it can be read before it disappears, or zero for ever.
    pub lasting: u32,
    /// The most frequent first.
    pub reactions: Vec<Reaction>,
    /// A call, instead of a message.
    pub call: Option<PastCall>,
    /// The same, in a group.
    pub group_call: Option<PastGroupCall>,
    pub outgoing: bool,
    /// Not yet with the relay.
    pub waiting: bool,
    /// Whether the other person's device has said that it has it. `None` if nobody will say
    /// it, as in groups.
    pub arrived: Option<bool>,
    /// Seconds since 1970, by this device's clock.
    pub time: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileKind {
    Photo,
    /// Moves and repeats, without sound.
    Animation,
    Sticker,
    Video,
    Voice,
    /// A short video, shown as a circle.
    VideoNote,
    /// Any file, which Tacita keeps and never opens.
    Document,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileState {
    Sending,
    /// It is large, so it waits for [`Tacita::fetch_file`].
    Offered,
    Fetching,
    Here,
    /// No longer on the relay. It can be asked for again.
    Gone,
}

pub struct ChatFile {
    /// Of a document, safe to show and to save under. Empty for the others.
    pub name: String,
    /// To pass to the methods about files.
    pub message: i64,
    pub kind: FileKind,
    pub format: FileFormat,
    pub state: FileState,
    /// How much of it has been sent or fetched, from 0 to 1.
    pub progress: f64,
    /// In pixels, or zero.
    pub width: u32,
    pub height: u32,
    /// In milliseconds, or zero.
    pub duration: u32,
    /// In bytes.
    pub size: i64,
    /// To show until the file is here: see [`Tacita::preview`]. For a voice, how loud it is
    /// over time, from 0 to 255.
    pub preview: Vec<u8>,
    /// Set if it can be opened only once, with [`Tacita::open_once`]: for how many seconds,
    /// or zero until it is closed.
    pub once: Option<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileFormat {
    Jpeg,
    Png,
    Gif,
    Webp,
    Mp4,
    M4a,
    Ogg,
    Unknown,
}

/// A file ready to be sent, without anything hidden in it.
pub struct Draft {
    pub kind: FileKind,
    pub format: FileFormat,
    pub width: u32,
    pub height: u32,
    pub duration: u32,
    /// Whether it was a photo with more pixels, which [`PictureUse::FullPhoto`] keeps.
    pub reduced: bool,
    /// As in [`ChatFile::name`].
    pub name: String,
    pub preview: Vec<u8>,
    pub data: Vec<u8>,
}

/// What a picture is chosen for.
#[derive(Clone, Copy)]
pub enum PictureUse {
    /// As large as a screen needs.
    Photo,
    /// As large as it is, or as the others can read.
    FullPhoto,
    Sticker,
    /// Small and square, to pass to [`Tacita::set_profile_picture`].
    Profile,
    /// To pass to [`Tacita::set_wallpaper_photo`].
    Wallpaper,
}

/// Red, green, blue and alpha of each pixel, with the colours multiplied by alpha.
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

pub struct Frame {
    pub picture: Picture,
    /// How long to show it, in milliseconds.
    pub duration: u32,
}

/// A picture that moves, read one moment at a time.
#[frb(opaque)]
pub struct Animation {
    data: Arc<[u8]>,
    side: u32,
    /// Only one thread at a time can read them.
    frames: Mutex<Frames>,
}

impl Animation {
    fn new(data: Vec<u8>, side: u32) -> Result<Animation, Problem> {
        let data: Arc<[u8]> = data.into();
        let frames = Frames::new(data.clone(), side).map_err(from_media)?;
        Ok(Animation {
            data,
            side,
            frames: Mutex::new(frames),
        })
    }

    /// The next moment. After the last it starts again.
    pub fn advance(&mut self) -> Result<Frame, Problem> {
        let frames = self
            .frames
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner);
        let next = match frames.next() {
            Some(next) => next,
            None => {
                *frames = Frames::new(self.data.clone(), self.side).map_err(from_media)?;
                frames.next().ok_or(Problem::BadPicture)?
            }
        };
        let (picture, duration) = next;
        Ok(Frame {
            picture: from_picture(picture),
            duration: u32::try_from(duration.as_millis()).unwrap_or(u32::MAX),
        })
    }
}

pub struct Sticker {
    pub id: i64,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GroupEventKind {
    Created,
    Added,
    Removed,
    Left,
    Renamed,
    /// Made an administrator, or no longer one.
    Appointed,
    Dismissed,
    /// Everyone can add people, or only administrators.
    Opened,
    Restricted,
    /// Someone reads with one device more, or less.
    DeviceAdded,
    DeviceRemoved,
    /// The next messages disappear after some time, or no longer.
    Timed,
}

/// Its author is that of the message.
pub struct GroupEvent {
    pub kind: GroupEventKind,
    /// Who it is about, if not the author. `None` can also mean this device's owner: see
    /// `about_you`.
    pub person: Option<String>,
    pub about_you: bool,
    /// The new name, if the group was renamed.
    pub name: String,
    /// As in [`ChatSummary::lasting`], if this has changed.
    pub lasting: u32,
}

pub struct GroupInvite {
    /// To pass to [`Tacita::join_group`].
    pub group: String,
    pub name: String,
    /// Whether it can still be accepted.
    pub open: bool,
}

pub struct GroupMember {
    /// To pass to the methods that change the group.
    pub id: String,
    /// What the chat with them is called here, or how they introduce themselves.
    pub name: String,
    /// How they introduce themselves, if it is not `name`.
    pub their_name: Option<String>,
    /// What to write after a `@` to call them. Never the name of the chat with them, which
    /// the others would read.
    pub mention: String,
    /// Whether there is a chat with them on this device.
    pub known: bool,
    /// Whether this device's owner has compared the codes with them.
    pub verified: bool,
    pub you: bool,
    pub admin: bool,
}

/// A chat with someone who is not in the group.
pub struct GroupGuest {
    pub chat: String,
    pub name: String,
}

pub struct GroupInfo {
    /// Empty until this device is let in.
    pub members: Vec<GroupMember>,
    /// Invited from this device, and still to accept.
    pub invited: Vec<GroupGuest>,
    /// Who could be invited.
    pub contacts: Vec<GroupGuest>,
    /// Whether everyone can add people, and not only administrators.
    pub open: bool,
    pub you_admin: bool,
    pub you_can_add: bool,
    /// Whether changes made here have not reached the relay yet.
    pub changing: bool,
}

/// What two people compare to be sure that nobody is between them.
pub struct SafetyCodes {
    pub yours: String,
    pub theirs: String,
    /// With how many devices the other person reads this chat, as far as it is known.
    pub devices: u32,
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
    messenger: Arc<Messenger>,
    updates: Arc<Mutex<Updates>>,
    call: Arc<Mutex<Option<CallStatus>>>,
    browser: Mutex<Option<BrowserLink>>,
}

impl Tacita {
    /// Opens the database at `path`, creating it if missing. `key` is 32 random
    /// bytes kept by the system. `global` is where people register, if not on the relay that
    /// comes with the app.
    pub fn open(path: String, key: Vec<u8>, global: Option<String>) -> Result<Tacita, Problem> {
        let key = key.try_into().map_err(|_| Problem::Locked)?;
        let store = Store::open(Path::new(&path), &Secret::Key(key)).map_err(from_core)?;
        let mut client = Client::open(store).map_err(from_core)?;
        if let Some(global) = global {
            client = client
                .with_global(parse_relay(&global)?)
                .map_err(from_core)?;
        }
        let updates = Arc::new(Mutex::new(Updates::default()));
        let call = Arc::new(Mutex::default());
        let (sender, last_call) = (updates.clone(), call.clone());
        // It must first exist.
        let itself = Arc::new(OnceLock::<Weak<Messenger>>::new());
        let known = itself.clone();
        let messenger = Messenger::start(client, move |update| {
            lock(&sender).send(match update {
                Update::Received(Event::Refused(_)) => return,
                Update::Received(Event::Unlinked) => AppUpdate::Unlinked,
                Update::Received(_) | Update::Sent | Update::MissedCall(_) => AppUpdate::Chats,
                Update::Online => AppUpdate::Online,
                Update::Offline(relay::Error::WrongKey) => AppUpdate::WrongRelay,
                Update::Offline(_) => AppUpdate::Offline,
                Update::NotSaved(_) => AppUpdate::NotSaved,
                Update::Voice(from, number, packet) => {
                    return sound::arrived(from, number, packet);
                }
                Update::Picture(from, picture) => return picture::arrived(from, picture),
                Update::Call(status) => {
                    sound::follow(&status, known.get().unwrap_or(&Weak::new()));
                    *lock(&last_call) = Some(status);
                    AppUpdate::Call
                }
            });
        });
        let messenger = Arc::new(messenger.map_err(from_messenger)?);
        let _ = itself.set(Arc::downgrade(&messenger));
        Ok(Tacita {
            messenger,
            updates,
            call,
            browser: Mutex::default(),
        })
    }

    /// Listen once. The first update comes at once: read everything when it arrives,
    /// and no change is missed.
    pub fn updates(&self, sink: StreamSink<AppUpdate>) {
        lock(&self.updates).listen(sink);
    }

    /// Those above the others first, then the most recent.
    pub fn chats(&self) -> Result<Vec<ChatSummary>, Problem> {
        let mut chats = self.with_client(Client::chats)?;
        // Those without messages go first: they were just created.
        chats.reverse();
        chats.sort_by_key(|chat| {
            let time = chat.last.as_ref().map(|message| message.time);
            std::cmp::Reverse(time.unwrap_or(SystemTime::now()))
        });
        chats.sort_by_key(|chat| chat.place != place::Place::Pinned);
        chats.into_iter().map(|chat| self.summary(chat)).collect()
    }

    /// The last `limit` messages, the most recent first.
    pub fn messages(&self, chat: String, limit: u32) -> Result<Vec<ChatMessage>, Problem> {
        let chat = self.find(&chat)?;
        let messages = self.with_client(|client| {
            let mut messages = match &chat.conversation {
                Some(conversation) => client.history(conversation, limit)?,
                None => Vec::new(),
            };
            messages.extend(client.drafts(chat.queue)?);
            Ok(messages)
        })?;
        let people = self.people(&chat)?;
        let mut shown = Vec::new();
        for message in messages.into_iter().rev() {
            let answers = message.content.answers();
            let Some(mut message) = self.message(message, &people)? else {
                continue;
            };
            if let (Some(id), Some(conversation)) = (answers, &chat.conversation) {
                message.quote = Some(self.quote(conversation, id, &people)?);
            }
            shown.push(message);
        }
        Ok(shown)
    }

    /// If the other person has not joined yet, the text leaves as soon as they do. `answers`
    /// is the [`ChatMessage::number`] of the message that it answers, if any, and `mentions`
    /// has the [`GroupMember::id`] of those whom it calls by name.
    pub fn send(
        &self,
        chat: String,
        text: String,
        answers: Option<i64>,
        mentions: Vec<String>,
    ) -> Result<(), Problem> {
        let chat = self.find(&chat)?;
        let mentions = mentions
            .iter()
            .map(|id| Ok(Identity::from_bytes(&unhex(id)?)));
        let mentions = mentions.collect::<Result<Vec<_>, Problem>>()?;
        let sent = match &chat.conversation {
            Some(conversation) if answers.is_some() || !mentions.is_empty() => {
                self.messenger.say(conversation, &text, answers, &mentions)
            }
            None if answers.is_some() => return Err(Problem::CannotAnswer),
            _ => self.messenger.write(chat.queue, &text),
        };
        sent.map_err(from_messenger)
    }

    /// Asks a question to everyone in a chat, with 2 to 12 different answers. `answers` as in
    /// [`Tacita::send`].
    pub fn send_poll(
        &self,
        chat: String,
        question: String,
        options: Vec<String>,
        multiple: bool,
        answers: Option<i64>,
    ) -> Result<(), Problem> {
        let conversation = self.find(&chat)?.conversation;
        let conversation = conversation.ok_or(Problem::CannotAnswer)?;
        let poll = poll::Poll::new(&question, &options, multiple).map_err(from_core)?;
        self.messenger
            .ask(&conversation, poll, answers)
            .map_err(from_messenger)
    }

    /// Chooses among the answers of a poll, by their places, instead of what was chosen
    /// before. None at all takes it back.
    pub fn vote(&self, chat: String, message: i64, choices: Vec<u32>) -> Result<(), Problem> {
        let conversation = self.find(&chat)?.conversation;
        let conversation = conversation.ok_or(Problem::CannotAnswer)?;
        let places: Vec<_> = choices.into_iter().map(|place| place as usize).collect();
        let choices = Choices::new(&places).map_err(from_core)?;
        self.change(|client| client.vote(&conversation, message, choices))
    }

    /// Writes again a message of this device's owner, or what is below its file, for everyone.
    pub fn edit(&self, chat: String, message: i64, text: String) -> Result<(), Problem> {
        let conversation = self.find(&chat)?.conversation;
        let conversation = conversation.ok_or(Problem::CannotAnswer)?;
        self.change(|client| client.edit(&conversation, message, &text))
    }

    /// Sends a message again in other chats. They are not told where it comes from.
    pub fn forward(&self, message: i64, chats: Vec<String>) -> Result<(), Problem> {
        let queues = chats.iter().map(|chat| Ok(self.find(chat)?.queue));
        let queues = queues.collect::<Result<Vec<_>, Problem>>()?;
        self.messenger
            .forward(message, &queues)
            .map_err(from_messenger)
    }

    /// Finds the messages with these words, in one chat or in all: the most recent first, and
    /// no more than a hundred.
    pub fn find_messages(
        &self,
        text: String,
        chat: Option<String>,
    ) -> Result<Vec<FoundMessage>, Problem> {
        let chat = chat.map(|chat| self.find(&chat)).transpose()?;
        let only = match &chat {
            Some(chat) => match &chat.conversation {
                Some(conversation) => Some(conversation),
                None => return Ok(Vec::new()),
            },
            None => None,
        };
        let found = self.with_client(|client| client.search(&text, only, 100))?;
        let chats = self.with_client(Client::chats)?;
        let mut people = HashMap::new();
        let mut shown = Vec::new();
        for found in found {
            let id = found.queue.to_bytes();
            let Some(chat) = chats.iter().find(|chat| chat.queue == found.queue) else {
                continue;
            };
            let people = match people.entry(id) {
                Entry::Occupied(known) => known.into_mut(),
                Entry::Vacant(new) => new.insert(self.people(chat)?),
            };
            if let Some(message) = self.message(found.message, people)? {
                shown.push(FoundMessage {
                    chat: hex(&id),
                    message,
                });
            }
        }
        Ok(shown)
    }

    /// Puts a chat above the others, away, or back among them.
    pub fn set_place(&self, chat: String, place: Place) -> Result<(), Problem> {
        let queue = self.find(&chat)?.queue;
        let place = match place {
            Place::Listed => place::Place::Listed,
            Place::Pinned => place::Place::Pinned,
            Place::Archived => place::Place::Archived,
        };
        self.change(|client| client.set_place(queue, place))
    }

    /// Puts one of the designs of the app behind the messages of a chat, or nothing. Only this
    /// device's owner sees it.
    pub fn set_wallpaper(&self, chat: String, design: Option<String>) -> Result<(), Problem> {
        let queue = self.find(&chat)?.queue;
        self.with_client(|client| client.set_wallpaper(queue, design.as_deref()))
    }

    /// The same with a photo made for [`PictureUse::Wallpaper`].
    pub fn set_wallpaper_photo(&self, chat: String, photo: Vec<u8>) -> Result<(), Problem> {
        let queue = self.find(&chat)?.queue;
        self.with_client(|client| client.set_wallpaper_photo(queue, &photo))
    }

    /// The photo behind the messages of a chat, at most `side` pixels long.
    pub fn wallpaper_photo(&self, chat: String, side: u32) -> Result<Option<Picture>, Problem> {
        let queue = self.find(&chat)?.queue;
        let photo = self.with_client(|client| client.wallpaper_photo(queue))?;
        photo.map(|data| self.preview(data, side)).transpose()
    }

    /// Writes all the chats, encrypted, in a new file. Returns the key that opens it, which
    /// must be shown now: it is not saved.
    pub fn back_up(&self, path: String, with_files: bool) -> Result<String, Problem> {
        let file = std::fs::File::create(&path).map_err(|_| Problem::Storage)?;
        let key = self.with_client(|client| client.back_up(file, with_files));
        if key.is_err() {
            // Not whole, so of no use.
            let _ = std::fs::remove_file(&path);
        }
        Ok(key?.to_string())
    }

    /// Brings back the chats of such a file, to be read.
    pub fn restore(&self, path: String, key: String) -> Result<Restored, Problem> {
        let key: BackupKey = key.parse().map_err(|_| Problem::WrongBackupKey)?;
        let file = std::fs::File::open(path).map_err(|_| Problem::Storage)?;
        let restored = self
            .messenger
            .with_client(|client| client.restore(std::io::BufReader::new(file), &key));
        let restored = match restored {
            Err(messenger::Error::Core(tacita_core::Error::Unsupported)) => {
                return Err(Problem::NewerBackup);
            }
            restored => restored.map_err(from_messenger)?,
        };
        Ok(Restored {
            chats: restored.chats,
            present: restored.present,
        })
    }

    /// Makes a picture that this device's owner has chosen ready to be sent: a photo or,
    /// if it moves, an animation, or a sticker.
    pub fn prepare(&self, data: Vec<u8>, purpose: PictureUse) -> Result<Draft, Problem> {
        let prepared = match purpose {
            PictureUse::Photo => tacita_media::prepare(&data, Size::Usual),
            PictureUse::FullPhoto => tacita_media::prepare(&data, Size::Full),
            PictureUse::Sticker => tacita_media::sticker(&data),
            PictureUse::Profile => tacita_media::avatar(&data),
            PictureUse::Wallpaper => tacita_media::wallpaper(&data),
        };
        let prepared = prepared.map_err(from_media)?;
        let kind = match (purpose, prepared.animated) {
            (PictureUse::Sticker, _) => FileKind::Sticker,
            (_, true) => FileKind::Animation,
            (_, false) => FileKind::Photo,
        };
        Ok(draft(kind, prepared))
    }

    /// The same for a picture that only the system can read. `pixels` has red, green, blue
    /// and alpha for each, not multiplied.
    pub fn prepare_pixels(
        &self,
        width: u32,
        height: u32,
        pixels: Vec<u8>,
        purpose: PictureUse,
    ) -> Result<Draft, Problem> {
        use tacita_media::{avatar_pixels, prepare_pixels, sticker_pixels, wallpaper_pixels};
        let prepared = match purpose {
            PictureUse::Photo => prepare_pixels(width, height, pixels, Size::Usual),
            PictureUse::FullPhoto => prepare_pixels(width, height, pixels, Size::Full),
            PictureUse::Sticker => sticker_pixels(width, height, pixels),
            PictureUse::Profile => avatar_pixels(width, height, pixels),
            PictureUse::Wallpaper => wallpaper_pixels(width, height, pixels),
        };
        let kind = match purpose {
            PictureUse::Sticker => FileKind::Sticker,
            _ => FileKind::Photo,
        };
        Ok(draft(kind, prepared.map_err(from_media)?))
    }

    /// Whether a file that this device's owner has chosen is a video.
    pub fn is_video(&self, data: Vec<u8>) -> bool {
        tacita_media::is_video(&data)
    }

    /// Makes a video ready to be sent. The system has read `moment`, at its full size, and
    /// how long it lasts, in milliseconds.
    pub fn prepare_video(
        &self,
        data: Vec<u8>,
        note: bool,
        moment: Picture,
        duration: u32,
    ) -> Result<Draft, Problem> {
        let kind = match note {
            true => FileKind::VideoNote,
            false => FileKind::Video,
        };
        let prepared = tacita_media::video(data, moment.width, moment.height, moment.pixels);
        Ok(Draft {
            duration,
            ..draft(kind, prepared.map_err(from_media)?)
        })
    }

    /// Makes a voice ready to be sent. `levels` say how loud it was, from 0 to 255.
    pub fn prepare_voice(
        &self,
        data: Vec<u8>,
        levels: Vec<u8>,
        duration: u32,
    ) -> Result<Draft, Problem> {
        let prepared = tacita_media::voice(data, &levels).map_err(from_media)?;
        Ok(Draft {
            duration,
            ..draft(FileKind::Voice, prepared)
        })
    }

    /// Makes any file ready to be sent, as it is.
    pub fn prepare_document(&self, name: String, data: Vec<u8>) -> Result<Draft, Problem> {
        if data.is_empty() {
            return Err(Problem::EmptyFile);
        }
        Ok(Draft {
            kind: FileKind::Document,
            format: FileFormat::Unknown,
            width: 0,
            height: 0,
            duration: 0,
            reduced: false,
            // Something must say that it is there.
            name: media::file_name(&name).unwrap_or_else(|| "file".into()),
            preview: Vec::new(),
            data,
        })
    }

    /// `answers` is as in [`Tacita::send`], and `once` as in [`ChatFile::once`]: only for a
    /// photo without a caption.
    pub fn send_file(
        &self,
        chat: String,
        draft: Draft,
        caption: String,
        answers: Option<i64>,
        once: Option<u8>,
    ) -> Result<(), Problem> {
        if draft.data.len() as u64 > media::MAX_FILE {
            return Err(Problem::FileTooLarge);
        }
        let side = |length: u32| u16::try_from(length).map_err(|_| Problem::BadPicture);
        let about = media::About {
            kind: to_kind(draft.kind),
            format: to_format(draft.format),
            width: side(draft.width)?,
            height: side(draft.height)?,
            duration: draft.duration,
            // It would show what can be seen only once.
            preview: match once {
                Some(_) => Vec::new(),
                None => draft.preview,
            },
            caption: caption.trim().to_owned(),
            name: draft.name,
        };
        let conversation = self.find(&chat)?.conversation.ok_or(Problem::Storage)?;
        let manner = Manner {
            answers,
            once: once.map(Viewing::from_seconds),
            forwarded: false,
        };
        self.messenger
            .send_file(&conversation, about, &draft.data, manner)
            .map_err(from_messenger)
    }

    /// Deletes a message from this person's devices or, with `everywhere`, asks those of
    /// everyone else to delete it too. Only the author can do that.
    pub fn delete_message(
        &self,
        chat: String,
        message: i64,
        everywhere: bool,
    ) -> Result<(), Problem> {
        let chat = self.find(&chat)?;
        self.change(|client| match (&chat.conversation, everywhere) {
            _ if message < 0 => client.forget_draft(chat.queue, message),
            (Some(conversation), true) => client.delete_message(conversation, message),
            (Some(conversation), false) => client.forget_message(conversation, message),
            (None, _) => Err(tacita_core::Error::UnknownConversation),
        })
    }

    /// Puts an emoji on a message, or takes it off if it is empty.
    pub fn react(&self, chat: String, message: i64, emoji: String) -> Result<(), Problem> {
        let conversation = self.find(&chat)?.conversation;
        let conversation = conversation.ok_or(Problem::CannotAnswer)?;
        self.change(|client| client.react(&conversation, message, &emoji))
    }

    /// Stops telling of what arrives in a chat until a time, in seconds since 1970, or starts
    /// again.
    pub fn mute(&self, chat: String, until: Option<i64>) -> Result<(), Problem> {
        let queue = self.find(&chat)?.queue;
        let until = until.map(|until| {
            let until = Duration::from_secs(until.max(0).unsigned_abs());
            SystemTime::UNIX_EPOCH.checked_add(until)
        });
        self.change(|client| client.mute(queue, until.flatten()))
    }

    /// Chooses how many seconds the next messages of a chat last, for everyone in it, or zero
    /// for ever. In a group only an administrator can.
    pub fn set_lasting(&self, chat: String, seconds: u32) -> Result<(), Problem> {
        let queue = self.find(&chat)?.queue;
        self.change(|client| client.set_lasting(queue, NonZeroU32::new(seconds)))
    }

    /// `None` if the app is never locked.
    pub fn app_lock(&self) -> Result<Option<AppLock>, Problem> {
        let lock = self.with_client(Client::lock)?;
        Ok(lock.map(|lock| AppLock {
            after: u32::try_from(lock.after.as_secs()).unwrap_or(u32::MAX),
            system: lock.system,
        }))
    }

    /// Chooses the code that opens the app, in place of the one before.
    pub fn set_app_code(&self, code: String, lock: AppLock) -> Result<(), Problem> {
        self.with_client(|client| client.set_code(&code, lock.into()))
    }

    /// Changes the rest, but not the code.
    pub fn set_app_lock(&self, lock: AppLock) -> Result<(), Problem> {
        self.with_client(|client| client.set_lock(lock.into()))
    }

    pub fn remove_app_lock(&self) -> Result<(), Problem> {
        self.with_client(Client::remove_code)
    }

    /// Whether this is the code that opens the app.
    pub fn try_app_code(&self, code: String) -> Result<CodeAnswer, Problem> {
        let answer = self.with_client(|client| client.try_code(&code))?;
        Ok(CodeAnswer {
            right: answer == Answer::Right,
            wait_until: match answer {
                Answer::Wait(until) => Some(seconds(until)),
                Answer::Right | Answer::Wrong => None,
            },
        })
    }

    /// Opens a photo that can be opened once, at most `side` pixels long. From here on it
    /// exists only in what this returns.
    pub fn open_once(&self, message: i64, side: u32) -> Result<Picture, Problem> {
        let data = self.messenger.open_once(message).map_err(from_messenger)?;
        self.preview(data, side)
    }

    /// Calls the other person, or enters the call of a group, starting it if there is none.
    /// What follows arrives as [`AppUpdate::Call`]. With `video` they are told that this
    /// camera is on, unless it is a group: there it is seen by those who come.
    pub fn start_call(&self, chat: String, video: bool) -> Result<(), Problem> {
        let chat = self.find(&chat)?;
        let conversation = chat.conversation.ok_or(Problem::NoCalls)?;
        let started = match chat.group {
            Some(_) => self.messenger.call_group(&conversation),
            None => self.messenger.call(&conversation, video),
        };
        started.map_err(from_messenger)
    }

    /// Finds out whether the calls of a group that seem to be going on are over. If so,
    /// [`AppUpdate::Chats`] follows.
    pub fn check_group_calls(&self, chat: String) -> Result<(), Problem> {
        if let Some(group) = self.find(&chat)?.conversation {
            self.messenger.check_group_calls(&group);
        }
        Ok(())
    }

    /// Who is speaking in the call of a group. There is no update about it: ask while it is
    /// on the screen.
    #[frb(sync)]
    pub fn speaking(&self) -> Vec<String> {
        sound::speaking().into_iter().map(call_id).collect()
    }

    /// The call of this moment, or the last one if it has ended. `None` if there has been
    /// none since the app started, or its chat has been deleted.
    pub fn current_call(&self) -> Result<Option<CallInfo>, Problem> {
        let chats = self.with_client(Client::chats)?;
        let of = |status: &CallStatus| {
            let with = Some(&status.conversation);
            let mut chats = chats.iter();
            chats.find(|it| it.conversation.as_ref() == with)
        };
        // Not while holding the call, which changes wait for.
        let group = (lock(&self.call).as_ref().and_then(of)).filter(|it| it.group.is_some());
        let members = match group {
            Some(chat) => self.with_client(|client| client.group(chat.queue))?.people,
            None => Vec::new(),
        };
        // Each is in the call with one of their devices.
        let mut owners = HashMap::new();
        let present = lock(&self.call).as_ref().and_then(|status| {
            let people = status.people.as_ref()?.iter().map(|it| it.who.clone());
            Some((status.conversation.clone(), people.collect::<Vec<_>>()))
        });
        if let Some((group, devices)) = present.filter(|_| !members.is_empty()) {
            for device in devices {
                if let Some(owner) = self.with_client(|client| client.whose(&group, &device))? {
                    owners.insert(device.as_bytes().to_vec(), owner);
                }
            }
        }
        let person = |attendee: &Attendee| {
            let mut members = members.iter();
            let who = owners.get(attendee.who.as_bytes()).unwrap_or(&attendee.who);
            let member = members.find(|it| it.identity == *who);
            CallPerson {
                id: call_id(attendee.tag.to_number()),
                name: member.map_or_else(|| short_code(&attendee.who), shown),
                muted: attendee.muted,
                films: attendee.films,
                paused: attendee.paused,
            }
        };
        let call = lock(&self.call);
        Ok(call.as_ref().and_then(|status| {
            let chat = of(status)?;
            let people = status.people.as_ref();
            Some(CallInfo {
                people: people.map(|people| people.iter().map(person).collect()),
                chat: hex(&chat.queue.to_bytes()),
                outgoing: status.outgoing,
                phase: call_phase(status.state.phase),
                weak: status.state.weak,
                talked: u32::try_from(status.state.talked.as_secs()).unwrap_or(u32::MAX),
                films: status.state.films,
                sees: status.state.sees,
                no_camera: status.no_camera.map(|why| match why {
                    group_call::NoCamera::TooMany => NoCamera::TooMany,
                    group_call::NoCamera::OldRelay => NoCamera::OldRelay,
                }),
                problem: status.problem.as_ref().map(from_relay),
            })
        }))
    }

    /// Answers whoever is calling. The microphone must be allowed.
    pub fn answer_call(&self) {
        self.messenger.answer();
    }

    /// Ends the call, or declines it.
    pub fn hang_up(&self) {
        self.messenger.hang_up();
    }

    /// The others hear silence. In a group they also see why.
    pub fn mute_call(&self, muted: bool) {
        sound::mute(muted);
        self.messenger.mute(muted);
    }

    /// Says whether this device's camera is on.
    pub fn film_call(&self, filming: bool) {
        self.messenger.film(filming);
    }

    /// The camera of someone is on the screen: until then nothing arrives from it. `person`
    /// is as in [`CallPerson::id`], or missing in a call between two. What arrives is taken
    /// from `lane`, a number never used before.
    pub fn look_at_call(&self, person: Option<String>, lane: i32) {
        let from = person.and_then(|id| u64::from_str_radix(&id, 16).ok());
        picture::look(lane, from.unwrap_or(0));
    }

    /// It is no longer there.
    pub fn look_away(&self, lane: i32) {
        picture::look_away(lane);
    }

    /// Asks for a file that was not fetched alone, or tries again.
    pub fn fetch_file(&self, message: i64) -> Result<(), Problem> {
        self.messenger.fetch_file(message).map_err(from_messenger)
    }

    /// The whole file, to be saved elsewhere.
    pub fn file(&self, message: i64) -> Result<Vec<u8>, Problem> {
        self.with_client(|client| client.file(message))
    }

    /// The picture in a message, at most `side` pixels long. If it moves, its first moment.
    pub fn picture(&self, message: i64, side: u32) -> Result<Picture, Problem> {
        self.preview(self.file(message)?, side)
    }

    /// The same moving, or `None` if it does not.
    pub fn animation(&self, message: i64, side: u32) -> Result<Option<Animation>, Problem> {
        Ok(Animation::new(self.file(message)?, side).ok())
    }

    /// Reads a small picture, or one just prepared.
    pub fn preview(&self, data: Vec<u8>, side: u32) -> Result<Picture, Problem> {
        let picture = tacita_media::view(&data, side).map_err(from_media)?;
        Ok(from_picture(picture))
    }

    /// The same moving, or `None` if it does not.
    pub fn preview_animation(
        &self,
        data: Vec<u8>,
        side: u32,
    ) -> Result<Option<Animation>, Problem> {
        Ok(Animation::new(data, side).ok())
    }

    /// The stickers kept on this device, the last used first.
    pub fn stickers(&self) -> Result<Vec<Sticker>, Problem> {
        let stickers = self.with_client(Client::stickers)?.into_iter();
        Ok(stickers
            .map(|sticker| Sticker {
                id: sticker.id,
                width: sticker.width.into(),
                height: sticker.height.into(),
            })
            .collect())
    }

    pub fn sticker(&self, id: i64) -> Result<Vec<u8>, Problem> {
        self.with_client(|client| client.sticker(id))
    }

    /// Adds a new sticker to those kept.
    pub fn add_sticker(&self, draft: Draft) -> Result<(), Problem> {
        if draft.data.len() > MAX_STICKER {
            return Err(Problem::FileTooLarge);
        }
        self.keep_sticker(&draft)
    }

    /// Adds the sticker in a message to those kept.
    pub fn add_received_sticker(&self, message: i64) -> Result<(), Problem> {
        // Prepared again: whoever sent it may have hidden something in it.
        self.add_sticker(self.prepare(self.file(message)?, PictureUse::Sticker)?)
    }

    pub fn send_sticker(&self, chat: String, id: i64, answers: Option<i64>) -> Result<(), Problem> {
        let draft = self.prepare(self.sticker(id)?, PictureUse::Sticker)?;
        // It becomes the last used.
        self.keep_sticker(&draft)?;
        self.send_file(chat, draft, String::new(), answers, None)
    }

    pub fn forget_sticker(&self, id: i64) -> Result<(), Problem> {
        self.with_client(|client| client.forget_sticker(id))
    }

    pub fn profile(&self) -> Result<Profile, Problem> {
        let profile = self.with_client(Client::profile)?;
        Ok(Profile {
            name: profile.name,
            picture: profile.picture,
            receipts: profile.receipts,
        })
    }

    /// Changes the name, also in the chats that had the one of before.
    pub fn set_profile_name(&self, name: String) -> Result<(), Problem> {
        self.messenger
            .set_profile_name(&name)
            .map_err(from_messenger)
    }

    /// Changes the picture to one made for [`PictureUse::Profile`], or removes it if it is
    /// empty.
    pub fn set_profile_picture(&self, picture: Vec<u8>) -> Result<(), Problem> {
        self.messenger
            .set_profile_picture(&picture)
            .map_err(from_messenger)
    }

    /// Chooses whether to tell the others that their messages have arrived.
    pub fn set_receipts(&self, wanted: bool) -> Result<(), Problem> {
        self.change(|client| client.set_receipts(wanted))
    }

    /// The picture of the other person, at most `side` pixels long.
    pub fn chat_picture(&self, chat: String, side: u32) -> Result<Option<Picture>, Problem> {
        let Some(conversation) = self.find(&chat)?.conversation else {
            return Ok(None);
        };
        let picture = self.with_client(|client| client.picture(&conversation))?;
        picture.map(|data| self.preview(data, side)).transpose()
    }

    /// The relays to propose for new chats, the preferred one first.
    pub fn relays(&self) -> Result<Vec<KnownRelay>, Problem> {
        let relays = self.with_client(Client::relays)?.into_iter();
        Ok(relays
            .map(|relay| KnownRelay {
                host: relay_name(&relay.address, relay.global),
                address: relay.address.to_string(),
                chats: relay.chats,
                global: relay.global,
            })
            .collect())
    }

    /// Adds a relay to those to propose, if it answers.
    pub fn add_relay(&self, relay: String) -> Result<(), Problem> {
        self.messenger
            .add_relay(&parse_relay(&relay)?)
            .map_err(from_messenger)
    }

    /// No longer proposes a relay. The chats that are there go on.
    pub fn remove_relay(&self, relay: String) -> Result<(), Problem> {
        let relay = parse_relay(&relay)?;
        self.with_client(|client| client.remove_relay(&relay))
    }

    /// Proposes this relay before the others.
    pub fn prefer_relay(&self, relay: String) -> Result<(), Problem> {
        let relay = parse_relay(&relay)?;
        self.with_client(|client| client.prefer_relay(&relay))
    }

    /// Creates a chat and the invite for it. The other person will see `your_name`, and
    /// never `name`, which is for this device's owner. Returns the chat's id.
    pub fn invite(
        &self,
        name: String,
        your_name: String,
        relay: String,
    ) -> Result<String, Problem> {
        let relay = parse_relay(&relay)?;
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
        Ok(self.invite_text(chat)?.and_then(|text| qr(&text)))
    }

    /// Looks for a QR code in a camera image and returns its text. `luma` holds one
    /// brightness byte per pixel, in rows that start every `stride` bytes.
    pub fn scan(&self, luma: Vec<u8>, width: u32, height: u32, stride: u32) -> Option<String> {
        tacita_qr::read(&luma, width as usize, height as usize, stride as usize)
    }

    /// Reads an invite or a public id, also from the message that it came with.
    pub fn read_code(&self, text: String) -> Result<CodeInfo, Problem> {
        let code = Code::find(&text).map_err(|_| Problem::InvalidInvite)?;
        Ok(CodeInfo {
            host: self.host(code.destination().address().relay())?,
            kind: match code {
                Code::Invite(_) => CodeKind::Invite,
                Code::PublicId(_) => CodeKind::PublicId,
                Code::Link(_) => CodeKind::Device,
            },
        })
    }

    /// Writes to someone by their public id, and receives on its relay. Show
    /// [`Tacita::read_code`] first. They will see `your_name`, and never `name`. Returns
    /// the chat's id.
    pub fn request(
        &self,
        code: String,
        name: String,
        your_name: String,
        text: String,
    ) -> Result<String, Problem> {
        let Ok(Code::PublicId(id)) = Code::find(&code) else {
            return Err(Problem::InvalidInvite);
        };
        let relay = id.destination.address().relay();
        let queue = self
            .messenger
            .request(&id, relay, &your_name, &text)
            .map_err(from_messenger)?;
        self.with_client(|client| client.rename(queue, name.trim()))?;
        Ok(hex(&queue.to_bytes()))
    }

    /// Those who have written to the public id and wait for an answer, the most recent
    /// first.
    pub fn requests(&self) -> Result<Vec<ContactRequest>, Problem> {
        let strangers = self.with_client(Client::strangers)?.into_iter().rev();
        Ok(strangers
            .map(|stranger| ContactRequest {
                id: stranger.number,
                name: stranger.name,
                text: stranger.text,
                time: seconds(stranger.time),
                seen: stranger.seen,
            })
            .collect())
    }

    /// Call it when the requests have been on the screen.
    pub fn mark_requests_seen(&self) -> Result<(), Problem> {
        self.with_client(Client::mark_strangers_seen)
    }

    /// Starts the chat. The other person will see `your_name`. Returns the chat's id.
    pub fn accept_request(&self, id: i64, your_name: String) -> Result<String, Problem> {
        let queue = self.messenger.accept_stranger(id).map_err(from_messenger)?;
        self.introduce_on(queue, &your_name)?;
        Ok(hex(&queue.to_bytes()))
    }

    /// Deletes a request without telling who sent it. If `block` is set, they cannot send
    /// another.
    pub fn refuse_request(&self, id: i64, block: bool) -> Result<(), Problem> {
        self.with_client(|client| client.refuse_stranger(id, block))
    }

    /// The text that lets anyone write to this device, if there is one.
    pub fn public_id(&self) -> Result<Option<String>, Problem> {
        let id: Option<PublicId> = self.with_client(Client::public_id)?;
        Ok(id.map(|id| id.to_string()))
    }

    /// The same as [`Tacita::public_id`], for a camera.
    pub fn public_id_qr(&self) -> Result<Option<QrCode>, Problem> {
        Ok(self.public_id()?.and_then(|text| qr(&text)))
    }

    /// Creates the public id. If there is one already, it stops working, and the new one is
    /// on the same relay if `relay` is empty. Of a user it is always on the global relay.
    pub fn create_public_id(&self, relay: String) -> Result<(), Problem> {
        let before = self.with_client(Client::public_id)?;
        let relay = match (self.global()?, before) {
            (Some(global), _) => global,
            (_, Some(id)) if relay.is_empty() => id.destination.address().relay().clone(),
            _ => parse_relay(&relay)?,
        };
        self.messenger
            .publish(&relay)
            .map(drop)
            .map_err(from_messenger)
    }

    /// Nobody can use the public id any more. The requests already here remain.
    pub fn delete_public_id(&self) -> Result<(), Problem> {
        self.messenger.unpublish().map_err(from_messenger)
    }

    /// The nickname of this person, and where a new one would be.
    pub fn nickname(&self) -> Result<NicknameInfo, Problem> {
        let (own, id) = self.with_client(|client| Ok((client.nickname()?, client.public_id()?)))?;
        let relay = self.nickname_relay(own.as_ref(), id.as_ref())?;
        Ok(NicknameInfo {
            host: relay.map(|relay| self.host(&relay)).transpose()?,
            here: own.as_ref().is_some_and(|own| own.here),
            lost: own.as_ref().is_some_and(|own| own.lost),
            name: own.map(|own| own.name.to_string()),
        })
    }

    /// Takes a nickname, and gives back the one from before. `relay` counts only if
    /// [`NicknameInfo::host`] is missing. It creates the public id if there is none.
    pub fn take_nickname(&self, name: String, relay: String) -> Result<(), Problem> {
        let name: Nickname = name.parse().map_err(from_core)?;
        let (own, id) = self.with_client(|client| Ok((client.nickname()?, client.public_id()?)))?;
        let relay = match self.nickname_relay(own.as_ref(), id.as_ref())? {
            Some(relay) => relay,
            None => parse_relay(&relay)?,
        };
        self.messenger
            .take_nickname(&relay, &name)
            .map_err(from_messenger)
    }

    /// From now on this device receives the requests, and not another of this person.
    pub fn receive_nickname_here(&self) -> Result<(), Problem> {
        match self.with_client(Client::nickname)? {
            Some(own) => self
                .messenger
                .take_nickname(&own.relay, &own.name)
                .map_err(from_messenger),
            None => Ok(()),
        }
    }

    /// Anyone can take the nickname then. The public id remains, except on the global relay:
    /// there this deletes the user.
    pub fn drop_nickname(&self) -> Result<(), Problem> {
        self.messenger.drop_nickname().map_err(from_messenger)?;
        match self.global()? {
            Some(_) => self.delete_public_id(),
            None => Ok(()),
        }
    }

    pub fn user(&self) -> Result<UserState, Problem> {
        Ok(match self.with_client(Client::user)? {
            User::Unneeded => UserState::Unneeded,
            User::Missing => UserState::Missing,
            User::Registered => UserState::Registered,
            User::Moved => UserState::Moved,
        })
    }

    pub fn recovery(&self) -> Result<RecoveryState, Problem> {
        Ok(match self.with_client(Client::recovery)? {
            Recovery::Unavailable => RecoveryState::Unavailable,
            Recovery::Missing => RecoveryState::Missing,
            Recovery::Ready => RecoveryState::Ready,
        })
    }

    /// A new recovery key, to show once: nothing remembers it. The one from before stops
    /// working.
    pub fn create_recovery_key(&self) -> Result<String, Problem> {
        let key = self.messenger.create_recovery().map_err(from_messenger)?;
        Ok(key.to_string())
    }

    /// Becomes the user that a recovery key is of. Only for a device without chats.
    pub fn recover(&self, key: String) -> Result<(), Problem> {
        let key = key.parse().map_err(from_core)?;
        self.messenger.recover(&key).map_err(from_messenger)
    }

    pub fn global_relay(&self) -> Result<GlobalRelay, Problem> {
        self.with_client(|client| {
            Ok(GlobalRelay {
                address: client.global().map(ToString::to_string),
                fixed: !client.can_set_global(),
            })
        })
    }

    /// Chooses the global relay if it answers, or none.
    pub fn set_global_relay(&self, address: Option<String>) -> Result<(), Problem> {
        let relay = address.as_deref().map(parse_relay).transpose()?;
        self.messenger
            .set_global(relay.as_ref())
            .map_err(from_messenger)
    }

    /// Looks for a nickname on the global relay or, if there is none, on all those that this
    /// device knows.
    pub fn search(&self, name: String) -> Result<SearchResult, Problem> {
        let name: Nickname = name.parse().map_err(from_core)?;
        let mut result = SearchResult {
            name: name.to_string(),
            found: Vec::new(),
            silent: Vec::new(),
        };
        for answer in self.messenger.find(&name).map_err(from_messenger)? {
            let host = self.host(&answer.relay)?;
            match answer.found {
                Ok(Some(found)) => result.found.push(FoundPerson {
                    host,
                    code: found.id.to_string(),
                    own: found.own,
                    chat: found.chat.map(|queue| hex(&queue.to_bytes())),
                }),
                Ok(None) => {}
                Err(error) => result.silent.push(SilentRelay {
                    host,
                    problem: from_messenger(error),
                }),
            }
        }
        Ok(result)
    }

    /// Accepts an invite and receives on its relay. Show [`Tacita::read_code`]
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
        self.change(|client| client.mark_read(queue))
    }

    /// Changes what this device's owner calls the other person.
    pub fn rename(&self, chat: String, name: String) -> Result<(), Problem> {
        let queue = self.find(&chat)?.queue;
        self.change(|client| client.rename(queue, name.trim()))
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
        let yours = self.with_client(Client::person)?;
        let theirs = self.with_client(|client| client.peer(&conversation))?;
        let readers = self.with_client(|client| client.readers(&conversation))?;
        let devices = readers.iter().filter(|(_, theirs)| *theirs).count();
        Ok(Some(SafetyCodes {
            devices: u32::try_from(devices.max(1)).unwrap_or(u32::MAX),
            yours: code(&yours),
            theirs: code(&theirs),
        }))
    }

    /// Notes whether this device's owner has compared the codes with the other person.
    pub fn set_verified(&self, chat: String, verified: bool) -> Result<(), Problem> {
        let conversation = self.find(&chat)?.conversation.ok_or(Problem::Storage)?;
        self.change(|client| client.set_verified(&conversation, verified))
    }

    /// What the other device must scan to compare the codes by itself.
    pub fn comparison_qr(&self, chat: String) -> Result<Option<QrCode>, Problem> {
        let conversation = self.find(&chat)?.conversation.ok_or(Problem::Storage)?;
        let text = self.with_client(|client| client.comparison(&conversation))?;
        Ok(qr(&text))
    }

    /// Compares the codes with what the other device shows. If they match the other
    /// person is verified. `None` if it is not a code for this.
    pub fn compare(&self, chat: String, scanned: String) -> Result<Option<bool>, Problem> {
        let conversation = self.find(&chat)?.conversation.ok_or(Problem::Storage)?;
        self.change(|client| match client.compare(&conversation, &scanned) {
            Err(tacita_core::Error::Malformed) => Ok(None),
            result => result.map(Some),
        })
    }

    /// Closes a chat for good, keeping its messages. The other side can no longer write.
    pub fn block(&self, chat: String) -> Result<(), Problem> {
        let queue = self.find(&chat)?.queue;
        self.messenger.block(queue).map_err(from_messenger)
    }

    /// The devices of this device's owner. Empty if there is only this one.
    pub fn devices(&self) -> Result<Vec<OwnDevice>, Problem> {
        let devices = self.with_client(Client::devices)?.into_iter();
        let devices = devices.map(|device| OwnDevice {
            id: hex(device.identity.as_bytes()),
            name: device.name,
            first: device.first,
            this: device.this,
        });
        Ok(devices.collect())
    }

    /// What another device must read to be of the same person. It works until
    /// [`Tacita::hide_device_code`], and only with [`Tacita::approve_device`].
    pub fn device_code(&self, relay: String) -> Result<DeviceCode, Problem> {
        let relay = parse_relay(&relay)?;
        let code = self
            .messenger
            .start_linking(&relay)
            .map_err(from_messenger)?;
        let text = code.to_string();
        let qr = qr(&text);
        Ok(DeviceCode { text, qr })
    }

    pub fn hide_device_code(&self) -> Result<(), Problem> {
        self.messenger.stop_linking().map_err(from_messenger)
    }

    /// Those who have read the code.
    pub fn new_devices(&self) -> Result<Vec<NewDevice>, Problem> {
        let new = self.with_client(Client::candidates)?.into_iter();
        let new = new.map(|device| NewDevice {
            id: device.number,
            name: device.name,
            digits: device.code,
            approved: device.approved,
        });
        Ok(new.collect())
    }

    /// The digits are the same on both screens. `this_name` is what to call this device, if
    /// it has no name yet.
    pub fn approve_device(&self, id: i64, this_name: String) -> Result<(), Problem> {
        self.messenger
            .approve(id, &this_name)
            .map_err(from_messenger)
    }

    pub fn refuse_device(&self, id: i64) -> Result<(), Problem> {
        self.with_client(|client| client.refuse(id))
    }

    /// Takes a device out of every chat, and tells it to delete everything.
    pub fn unlink_device(&self, id: String) -> Result<(), Problem> {
        let device = Identity::from_bytes(&unhex(&id)?);
        self.messenger.unlink(&device).map_err(from_messenger)
    }

    /// Asks to be a device of whoever shows this code. `name` is what to call this one.
    /// Returns the digits to compare.
    pub fn link_to(&self, code: String, name: String) -> Result<String, Problem> {
        match Code::find(&code) {
            Ok(Code::Link(code)) => self.messenger.link_to(&code, &name).map_err(from_messenger),
            _ => Err(Problem::InvalidInvite),
        }
    }

    /// The digits to compare, while this device waits to be let in.
    pub fn link_digits(&self) -> Result<Option<String>, Problem> {
        self.with_client(Client::link_digits)
    }

    /// Changes one's mind after [`Tacita::link_to`].
    pub fn cancel_link(&self) -> Result<(), Problem> {
        self.messenger.cancel_link().map_err(from_messenger)
    }

    /// Whether the first device has removed this one. Then delete the database.
    pub fn is_unlinked(&self) -> Result<bool, Problem> {
        self.with_client(Client::is_unlinked)
    }

    /// The domain that this device speaks for, if it is a company's.
    pub fn company(&self) -> Result<Option<String>, Problem> {
        let domain = self.with_client(Client::company)?;
        Ok(domain.map(|domain| domain.to_string()))
    }

    /// What to publish so that a domain names this device. Accepts a web address too.
    pub fn company_record(&self, domain: String) -> Result<DnsRecord, Problem> {
        let identity = self.with_client(Client::identity)?;
        Ok(DnsRecord {
            name: parse_domain(&domain)?.record_name(),
            value: record_value(&identity),
        })
    }

    /// Makes this the device of a company, if the domain names it. Asks the DNS.
    pub fn become_company(&self, domain: String) -> Result<(), Problem> {
        let domain = parse_domain(&domain)?;
        self.messenger
            .become_company(&domain)
            .map_err(|error| match error {
                messenger::Error::Core(tacita_core::Error::Rejected) => Problem::NoRecord,
                error => from_messenger(error),
            })
    }

    pub fn leave_company(&self) -> Result<(), Problem> {
        self.with_client(Client::leave_company)
    }

    /// Creates a group and invites the people in `chats`, at least one. It uses the relay
    /// of the first. Returns the group's id, to use as that of a chat.
    pub fn create_group(
        &self,
        name: String,
        your_name: String,
        chats: Vec<String>,
    ) -> Result<String, Problem> {
        let mut contacts = Vec::new();
        for chat in &chats {
            let chat = self.find(chat)?;
            let conversation = chat.conversation.ok_or(Problem::Storage)?;
            contacts.push((self.relay_of(chat.queue)?, conversation));
        }
        let relay = contacts.first().ok_or(Problem::Storage)?.0.clone();
        // Before creating anything.
        if contacts.iter().any(|(other, _)| *other != relay) {
            return Err(Problem::OtherRelay);
        }
        let group = self
            .messenger
            .create_group(&relay, &name, &your_name)
            .map_err(from_messenger)?;
        for (_, contact) in &contacts {
            self.messenger
                .invite_to_group(group, contact)
                .map_err(from_messenger)?;
        }
        Ok(hex(&group.to_bytes()))
    }

    pub fn group(&self, group: String) -> Result<GroupInfo, Problem> {
        let group = self.find(&group)?;
        let queue = group.queue;
        let relay = match group.restored {
            // It is on none.
            true => None,
            false => Some(self.relay_of(queue)?),
        };
        let me = self.with_client(Client::person)?;
        let info = self.with_client(|client| client.group(queue))?;
        let admin = |person: &Person| person.identity == me && person.admin;
        let you_admin = info.people.iter().any(admin);
        let mut contacts = Vec::new();
        for chat in self.with_client(Client::chats)? {
            let Some(conversation) = &chat.conversation else {
                continue;
            };
            let person = chat.group.is_none() && chat.company.is_none();
            let ready = person && chat.connected && !chat.closed;
            if !ready
                || info.invited.contains(&chat.queue)
                || Some(self.relay_of(chat.queue)?) != relay
            {
                continue;
            }
            let peer = self.with_client(|client| client.peer(conversation))?;
            if !info.people.iter().any(|p| p.member && p.identity == peer) {
                contacts.push(guest(&chat));
            }
        }
        let chats = self.with_client(Client::chats)?;
        let invited = chats
            .iter()
            .filter(|chat| info.invited.contains(&chat.queue));
        let mut members: Vec<_> = (info.people.iter())
            .filter(|person| person.member)
            .map(|person| GroupMember {
                id: hex(person.identity.as_bytes()),
                name: shown(person),
                their_name: Some(person.name.clone())
                    .filter(|name| !name.is_empty() && *name != shown(person)),
                mention: called(person),
                known: person.known_as.is_some(),
                verified: person.verified,
                you: person.identity == me,
                admin: person.admin,
            })
            .collect();
        members.sort_by_key(|member| (!member.you, member.name.to_lowercase()));
        Ok(GroupInfo {
            members,
            invited: invited.map(guest).collect(),
            contacts,
            open: info.open,
            you_admin,
            you_can_add: you_admin || info.open,
            changing: info.changing,
        })
    }

    pub fn invite_to_group(&self, group: String, chat: String) -> Result<(), Problem> {
        let queue = self.find(&group)?.queue;
        let contact = self.find(&chat)?.conversation.ok_or(Problem::Storage)?;
        self.messenger
            .invite_to_group(queue, &contact)
            .map_err(from_messenger)
    }

    pub fn cancel_group_invite(&self, group: String, chat: String) -> Result<(), Problem> {
        let queue = self.find(&group)?.queue;
        let contact = self.find(&chat)?.conversation.ok_or(Problem::Storage)?;
        self.with_client(|client| client.cancel_group_invite(queue, &contact))
    }

    /// Accepts a [`GroupInvite`]. The other members will see `your_name`. Returns the id
    /// to use as that of a chat.
    pub fn join_group(&self, group: String, your_name: String) -> Result<String, Problem> {
        let group = ConversationId::from_bytes(unhex(&group)?);
        let queue = self
            .messenger
            .join_group(&group, &your_name)
            .map_err(from_messenger)?;
        Ok(hex(&queue.to_bytes()))
    }

    pub fn rename_group(&self, group: String, name: String) -> Result<(), Problem> {
        self.change_group(&group, &GroupChange::Rename(name))
    }

    /// Chooses whether everyone can add people, or only administrators.
    pub fn open_group(&self, group: String, open: bool) -> Result<(), Problem> {
        self.change_group(&group, &GroupChange::Open(open))
    }

    pub fn set_group_admin(
        &self,
        group: String,
        member: String,
        admin: bool,
    ) -> Result<(), Problem> {
        let member = Identity::from_bytes(&unhex(&member)?);
        self.change_group(&group, &GroupChange::Admin(member, admin))
    }

    pub fn remove_from_group(&self, group: String, member: String) -> Result<(), Problem> {
        let member = Identity::from_bytes(&unhex(&member)?);
        self.change_group(&group, &GroupChange::Remove(member))
    }

    /// Reads what a page shows in order to be linked. Returns the host of its relay, which
    /// must be one that this device uses.
    pub fn read_browser_code(&self, text: String) -> Result<String, Problem> {
        let (_, relay) = self.browser_code(&text)?;
        Ok(relay.host().to_owned())
    }

    /// Links the page that shows this code, in place of the last one. Whoever is in front of
    /// it will do what the app answers to its messages.
    pub fn link_browser(
        &self,
        code: String,
        events: StreamSink<BrowserEvent>,
    ) -> Result<(), Problem> {
        let (code, relay) = self.browser_code(&code)?;
        // The last one must end first, or it could take the events of this one.
        *lock(&self.browser) = None;
        let link = BrowserLink::start(relay, &code, move |event| {
            // Fails only while the app is closing.
            let _ = events.add(browser_event(event));
        });
        *lock(&self.browser) = Some(link.map_err(|_| Problem::Storage)?);
        Ok(())
    }

    /// Sends a message to the page. Those sent while it is away are lost. Not in the
    /// background, so that they leave in order.
    #[frb(sync)]
    pub fn tell_browser(&self, message: Vec<u8>) {
        if let Some(link) = &*lock(&self.browser) {
            link.send(message);
        }
    }

    #[frb(sync)]
    pub fn close_browser(&self) {
        *lock(&self.browser) = None;
    }

    fn browser_code(&self, text: &str) -> Result<(browser::Code, RelayAddress), Problem> {
        let code: browser::Code = text.parse().map_err(|_| Problem::InvalidInvite)?;
        let mailboxes = self.with_client(Client::mailboxes)?.into_iter().rev();
        let mut relays = mailboxes.map(|mailbox| mailbox.address().relay().clone());
        let relay = relays.find(|relay| *relay.key() == code.relay);
        Ok((code, relay.ok_or(Problem::UnknownRelay)?))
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

    fn change_group(&self, group: &str, change: &GroupChange) -> Result<(), Problem> {
        let queue = self.find(group)?.queue;
        self.messenger
            .change_group(queue, change)
            .map_err(from_messenger)
    }

    fn relay_of(&self, queue: QueueId) -> Result<RelayAddress, Problem> {
        let mut mailboxes = self.with_client(Client::mailboxes)?.into_iter();
        let mailbox = mailboxes.find(|mailbox| mailbox.address().queue() == queue);
        Ok(mailbox.ok_or(Problem::Storage)?.address().relay().clone())
    }

    /// Everyone who is or was in a group, or the other side of a chat between two people.
    fn people(&self, chat: &client::Chat) -> Result<Vec<Person>, Problem> {
        if chat.group.is_none() {
            let Some(conversation) = &chat.conversation else {
                return Ok(Vec::new());
            };
            return Ok(vec![Person {
                identity: self.with_client(|client| client.peer(conversation))?,
                name: chat.peer_name.clone(),
                known_as: Some(chat.name.clone()),
                verified: chat.verified,
                member: true,
                admin: false,
            }]);
        }
        let group: Group = self.with_client(|client| client.group(chat.queue))?;
        Ok(group.people)
    }

    fn summary(&self, chat: client::Chat) -> Result<ChatSummary, Problem> {
        let last = match chat.last.clone() {
            Some(last) => self.message(last, &self.people(&chat)?)?,
            None => None,
        };
        Ok(ChatSummary {
            id: hex(&chat.queue.to_bytes()),
            state: match (&chat.conversation, chat.connected) {
                _ if chat.closed => ChatState::Closed,
                (None, _) if chat.asked => ChatState::Asked,
                (None, _) if chat.group.is_none() => ChatState::Invited,
                (_, false) => ChatState::Connecting,
                (_, true) => ChatState::Ready,
            },
            group: chat.group.is_some(),
            name: chat.group.unwrap_or(chat.name),
            their_name: chat.peer_name,
            your_name: chat.own_name,
            verified: chat.verified,
            company: chat.company.map(|company| Company {
                domain: company.domain.to_string(),
                proven: company.proven,
            }),
            picture: chat.picture.map(|tag| hex(&tag)),
            blocked: chat.blocked,
            must_wait: chat.left == Some(0),
            unread: chat.unread,
            answered: chat.answered,
            muted_until: chat.muted.map(seconds),
            lasting: chat.lasting.map_or(0, NonZeroU32::get),
            place: match chat.place {
                place::Place::Listed => Place::Listed,
                place::Place::Pinned => Place::Pinned,
                place::Place::Archived => Place::Archived,
            },
            wallpaper: chat.wallpaper.map(|wallpaper| match wallpaper {
                wallpaper::Wallpaper::Design(name) => Wallpaper {
                    design: Some(name),
                    photo: None,
                },
                wallpaper::Wallpaper::Photo(tag) => Wallpaper {
                    design: None,
                    photo: Some(hex(&tag)),
                },
            }),
            mentioned: chat.mentioned,
            revised: chat.revised.map(|revised| Revised {
                count: revised.count,
                last: revised.last,
            }),
            restored: chat.restored,
            last,
        })
    }

    /// What another message answers, as this device has it.
    fn quote(
        &self,
        conversation: &ConversationId,
        id: MessageId,
        people: &[Person],
    ) -> Result<Quote, Problem> {
        let found = self.with_client(|client| client.find(conversation, id))?;
        let found = match found {
            Some(message) => self.message(message, people)?,
            None => None,
        };
        let Some(message) = found.filter(|message| !message.deleted) else {
            return Ok(Quote {
                number: None,
                author: None,
                outgoing: false,
                text: String::new(),
                file: None,
                once: false,
            });
        };
        let once = message.spent || message.file.as_ref().is_some_and(|it| it.once.is_some());
        Ok(Quote {
            number: Some(message.number),
            author: message.author,
            outgoing: message.outgoing,
            text: match &message.file {
                Some(file) if message.text.is_empty() => file.name.clone(),
                _ => message.text,
            },
            file: (message.file.map(|it| it.kind)).or(once.then_some(FileKind::Photo)),
            once,
        })
    }

    /// `None` for content that is never shown. The quote is left out.
    fn message(
        &self,
        message: client::Message,
        people: &[Person],
    ) -> Result<Option<ChatMessage>, Problem> {
        let name = |identity: &Identity| {
            let person = people.iter().find(|person| person.identity == *identity);
            person.map_or_else(|| short_code(identity), shown)
        };
        let mut shown = ChatMessage {
            number: message.number,
            known: message.content.is_said() && message.id.is_some(),
            quote: None,
            spent: false,
            later: false,
            deleted: false,
            edited: message.edited,
            editable_until: message.editable_until().map(seconds),
            forwarded: message
                .content
                .extras()
                .is_some_and(|extras| extras.forwarded),
            mentions: Vec::new(),
            mentions_you: false,
            lasting: message.content.extras().map_or(0, lasting),
            reactions: reactions(message.reactions, name),
            arrived: message.arrived,
            text: String::new(),
            author: message.sender.as_ref().map(&name),
            event: None,
            invite: None,
            file: None,
            poll: None,
            call: None,
            group_call: None,
            outgoing: message.outgoing,
            waiting: message.waiting,
            time: seconds(message.time),
        };
        if let Some(Extras { mentions, .. }) = message.content.extras()
            && !mentions.is_empty()
        {
            let me = self.with_client(Client::person)?;
            shown.mentions_you = mentions.contains(&me);
            let those = people
                .iter()
                .filter(|person| mentions.contains(&person.identity));
            shown.mentions = those.map(called).collect();
        }
        match message.content.into_body() {
            Content::Text(text) => shown.text = text,
            Content::Media(media) => {
                shown.text.clone_from(&media.about.caption);
                shown.file = Some(file(message.number, media, message.file));
            }
            Content::Once(media, viewing) => {
                shown.file = Some(ChatFile {
                    once: Some(viewing.seconds()),
                    ..file(message.number, media, message.file)
                });
            }
            Content::Spent(_) => shown.spent = true,
            Content::Poll(poll) => {
                poll.question().clone_into(&mut shown.text);
                shown.poll = Some(tally(&poll, &message.votes, name));
            }
            Content::Later => shown.later = true,
            Content::Deleted => shown.deleted = true,
            Content::GroupInvite(group, name) => {
                shown.invite = Some(GroupInvite {
                    open: !message.outgoing
                        && self.with_client(|client| client.can_join(&group))?,
                    group: hex(group.as_bytes()),
                    name: clean_name(&name),
                });
            }
            Content::CallRecord(outcome) => {
                let (outcome, talked) = match outcome {
                    content::CallOutcome::Unanswered => (CallOutcome::Unanswered, 0),
                    content::CallOutcome::Declined => (CallOutcome::Declined, 0),
                    content::CallOutcome::Busy => (CallOutcome::Busy, 0),
                    content::CallOutcome::Answered(talked) => (CallOutcome::Answered, talked),
                };
                shown.call = Some(PastCall { outcome, talked });
            }
            Content::GroupCallRecord(call) => {
                shown.group_call = Some(PastGroupCall {
                    over: call.over,
                    talked: call.talked,
                });
            }
            Content::Note(note) => {
                let me = self.with_client(Client::person)?;
                shown.event = Some(event(&note, &me, name));
            }
            _ => return Ok(None),
        }
        Ok(Some(shown))
    }

    fn keep_sticker(&self, draft: &Draft) -> Result<(), Problem> {
        let side = |length: u32| u16::try_from(length).map_err(|_| Problem::BadPicture);
        let (width, height) = (side(draft.width)?, side(draft.height)?);
        let format = to_format(draft.format);
        self.with_client(|client| client.keep_sticker(format, width, height, &draft.data))
    }

    fn introduce_on(&self, queue: QueueId, name: &str) -> Result<(), Problem> {
        self.messenger
            .introduce(queue, name)
            .map_err(from_messenger)
    }

    /// The same, for what the other devices or people should know.
    fn change<T>(
        &self,
        work: impl FnOnce(&mut Client) -> tacita_core::Result<T>,
    ) -> Result<T, Problem> {
        self.messenger.change(work).map_err(from_messenger)
    }

    fn global(&self) -> Result<Option<RelayAddress>, Problem> {
        self.with_client(|client| Ok(client.global().cloned()))
    }

    /// How to call a relay on the screen.
    fn host(&self, relay: &RelayAddress) -> Result<String, Problem> {
        Ok(relay_name(relay, self.global()?.as_ref() == Some(relay)))
    }

    /// Where the nickname is or has to be: on the global relay or, if there is none, where
    /// the public id is, because it leads there.
    fn nickname_relay(
        &self,
        own: Option<&OwnNickname>,
        id: Option<&PublicId>,
    ) -> Result<Option<RelayAddress>, Problem> {
        let public = id.map(|id| id.destination.address().relay());
        let chosen = public.or(own.map(|own| &own.relay));
        Ok(self.global()?.or_else(|| chosen.cloned()))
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

fn seconds(time: SystemTime) -> i64 {
    let time = time.duration_since(SystemTime::UNIX_EPOCH);
    i64::try_from(time.unwrap_or_default().as_secs()).unwrap_or(i64::MAX)
}

/// Those with the same emoji together.
fn reactions(all: Vec<acts::Reaction>, name: impl Fn(&Identity) -> String) -> Vec<Reaction> {
    let mut shown: Vec<Reaction> = Vec::new();
    for reaction in all {
        let place = shown.iter().position(|it| it.emoji == reaction.emoji);
        let place = place.unwrap_or_else(|| {
            shown.push(Reaction {
                emoji: reaction.emoji,
                count: 0,
                yours: false,
                people: Vec::new(),
            });
            shown.len() - 1
        });
        let same = &mut shown[place];
        same.count += 1;
        same.yours |= reaction.ours;
        same.people.extend(reaction.sender.as_ref().map(&name));
    }
    shown.sort_by_key(|reaction| std::cmp::Reverse(reaction.count));
    shown
}

/// What everyone has chosen.
fn tally(poll: &poll::Poll, votes: &[acts::Vote], name: impl Fn(&Identity) -> String) -> Poll {
    let count = |chosen: &dyn Fn(&acts::Vote) -> bool| {
        let count = votes.iter().filter(|vote| chosen(vote)).count();
        u32::try_from(count).unwrap_or(u32::MAX)
    };
    let option = |(place, text): (usize, &String)| {
        let those = votes.iter().filter(|vote| vote.choices.has(place));
        PollOption {
            text: text.clone(),
            count: count(&|vote| vote.choices.has(place)),
            yours: those.clone().any(|vote| vote.ours),
            people: those
                .filter_map(|vote| vote.sender.as_ref())
                .map(&name)
                .collect(),
        }
    };
    Poll {
        options: poll.options().iter().enumerate().map(option).collect(),
        multiple: poll.multiple(),
        voters: count(&|vote| vote.choices != Choices::default()),
    }
}

fn file(message: i64, media: media::Media, state: Option<files::FileState>) -> ChatFile {
    use files::FileState::*;
    let share = |done: u32, all: u32| f64::from(done) / f64::from(all.max(1));
    let (state, progress) = match state {
        Some(Sending(done, all)) => (FileState::Sending, share(done, all)),
        Some(Fetching(done, all)) => (FileState::Fetching, share(done, all)),
        Some(Offered) => (FileState::Offered, 0.0),
        Some(Here) => (FileState::Here, 1.0),
        Some(Gone) | None => (FileState::Gone, 0.0),
    };
    ChatFile {
        message,
        state,
        progress,
        kind: match media.about.kind {
            media::Kind::Photo => FileKind::Photo,
            media::Kind::Animation => FileKind::Animation,
            media::Kind::Sticker => FileKind::Sticker,
            media::Kind::Video => FileKind::Video,
            media::Kind::Voice => FileKind::Voice,
            media::Kind::VideoNote => FileKind::VideoNote,
            media::Kind::Document => FileKind::Document,
        },
        format: match media.about.format {
            media::Format::Jpeg => FileFormat::Jpeg,
            media::Format::Png => FileFormat::Png,
            media::Format::Gif => FileFormat::Gif,
            media::Format::Webp => FileFormat::Webp,
            media::Format::Mp4 => FileFormat::Mp4,
            media::Format::M4a => FileFormat::M4a,
            media::Format::Ogg => FileFormat::Ogg,
            media::Format::Unknown => FileFormat::Unknown,
        },
        width: media.about.width.into(),
        height: media.about.height.into(),
        duration: media.about.duration,
        size: i64::try_from(media.size()).unwrap_or(i64::MAX),
        preview: media.about.preview,
        name: media.about.name,
        once: None,
    }
}

fn call_phase(phase: Phase) -> CallPhase {
    match phase {
        Phase::Reaching => CallPhase::Reaching,
        Phase::Ringing => CallPhase::Ringing,
        Phase::Talking => CallPhase::Talking,
        Phase::Ended(ending) => match ending {
            Ending::HungUp => CallPhase::HungUp,
            Ending::Unanswered => CallPhase::Unanswered,
            Ending::Declined => CallPhase::Declined,
            Ending::Busy => CallPhase::Busy,
            Ending::Lost => CallPhase::Lost,
            Ending::Failed => CallPhase::Failed,
            Ending::Elsewhere => CallPhase::Elsewhere,
        },
    }
}

fn to_kind(kind: FileKind) -> media::Kind {
    match kind {
        FileKind::Photo => media::Kind::Photo,
        FileKind::Animation => media::Kind::Animation,
        FileKind::Sticker => media::Kind::Sticker,
        FileKind::Video => media::Kind::Video,
        FileKind::Voice => media::Kind::Voice,
        FileKind::VideoNote => media::Kind::VideoNote,
        FileKind::Document => media::Kind::Document,
    }
}

fn to_format(format: FileFormat) -> media::Format {
    match format {
        FileFormat::Jpeg => media::Format::Jpeg,
        FileFormat::Png => media::Format::Png,
        FileFormat::Gif => media::Format::Gif,
        FileFormat::Webp => media::Format::Webp,
        FileFormat::Mp4 => media::Format::Mp4,
        FileFormat::M4a => media::Format::M4a,
        FileFormat::Ogg => media::Format::Ogg,
        FileFormat::Unknown => media::Format::Unknown,
    }
}

fn draft(kind: FileKind, prepared: tacita_media::Prepared) -> Draft {
    Draft {
        kind,
        format: match prepared.format {
            tacita_media::Format::Jpeg => FileFormat::Jpeg,
            tacita_media::Format::Png => FileFormat::Png,
            tacita_media::Format::Gif => FileFormat::Gif,
            tacita_media::Format::Webp => FileFormat::Webp,
            tacita_media::Format::Mp4 => FileFormat::Mp4,
            tacita_media::Format::M4a => FileFormat::M4a,
            tacita_media::Format::Ogg => FileFormat::Ogg,
        },
        width: prepared.width,
        height: prepared.height,
        duration: 0,
        reduced: prepared.reduced,
        name: String::new(),
        preview: prepared.preview,
        data: prepared.data,
    }
}

fn from_picture(picture: tacita_media::Picture) -> Picture {
    Picture {
        width: picture.width,
        height: picture.height,
        pixels: picture.pixels,
    }
}

fn from_media(error: tacita_media::Error) -> Problem {
    match error {
        tacita_media::Error::Unreadable => Problem::BadPicture,
        tacita_media::Error::TooLarge => Problem::FileTooLarge,
    }
}

fn lasting(extras: &Extras) -> u32 {
    extras.lasting.map_or(0, NonZeroU32::get)
}

fn event(note: &Note, me: &Identity, name: impl Fn(&Identity) -> String) -> GroupEvent {
    use GroupEventKind::*;
    let (kind, about) = match note {
        Note::Created => (Created, None),
        Note::Added(who) => (Added, Some(who)),
        Note::Removed(who) => (Removed, Some(who)),
        Note::Left => (Left, None),
        Note::Renamed(_) => (Renamed, None),
        Note::Admin(who, true) => (Appointed, Some(who)),
        Note::Admin(who, false) => (Dismissed, Some(who)),
        Note::Open(true) => (Opened, None),
        Note::Open(false) => (Restricted, None),
        Note::Device(who, true) => (DeviceAdded, Some(who)),
        Note::Device(who, false) => (DeviceRemoved, Some(who)),
        Note::Lasting(_) => (Timed, None),
    };
    GroupEvent {
        kind,
        about_you: about == Some(me),
        person: about.filter(|who| *who != me).map(name),
        name: match note {
            Note::Renamed(name) => name.clone(),
            _ => String::new(),
        },
        lasting: match note {
            Note::Lasting(seconds) => *seconds,
            _ => 0,
        },
    }
}

/// What this device's owner knows someone as, or how they introduce themselves.
fn shown(person: &Person) -> String {
    let names = [person.known_as.as_ref(), Some(&person.name)];
    let name = names.into_iter().flatten().find(|name| !name.is_empty());
    name.cloned()
        .unwrap_or_else(|| short_code(&person.identity))
}

/// What everyone in a group can call a member: what they call themselves, or their code.
fn called(person: &Person) -> String {
    match person.name.is_empty() {
        true => short_code(&person.identity),
        false => person.name.clone(),
    }
}

/// How the app knows someone in a call. In Dart a number could lose digits.
fn call_id(number: u64) -> String {
    format!("{number:016x}")
}

/// To tell apart people without a name.
fn short_code(identity: &Identity) -> String {
    code(identity).chars().take(9).collect()
}

fn guest(chat: &client::Chat) -> GroupGuest {
    let names = [&chat.name, &chat.peer_name];
    let name = names.into_iter().find(|name| !name.is_empty());
    GroupGuest {
        chat: hex(&chat.queue.to_bytes()),
        name: name.cloned().unwrap_or_default(),
    }
}

/// Chat apps may break a long text into lines.
fn parse_invite(text: &str) -> Result<Invite, Problem> {
    match Code::find(text) {
        Ok(Code::Invite(invite)) => Ok(invite),
        _ => Err(Problem::InvalidInvite),
    }
}

fn parse_relay(text: &str) -> Result<RelayAddress, Problem> {
    text.trim().parse().map_err(|_| Problem::InvalidRelay)
}

/// The global relay has a name that everyone knows it by. No host can be called so,
/// because the others show at least a port or a domain.
fn relay_name(relay: &RelayAddress, global: bool) -> String {
    let host = if global { "global" } else { relay.host() };
    host.to_owned()
}

/// People may copy it from the address bar.
fn parse_domain(text: &str) -> Result<Domain, Problem> {
    let text = text.trim().to_lowercase();
    let host = text
        .split_once("://")
        .map_or(text.as_str(), |(_, rest)| rest);
    let host = host.split('/').next().unwrap_or_default();
    host.parse().map_err(|_| Problem::InvalidDomain)
}

fn qr(text: &str) -> Option<QrCode> {
    tacita_qr::Code::new(text).map(|code| QrCode {
        size: code.size() as u32,
        border: tacita_qr::BORDER as u32,
        squares: code.squares().iter().copied().map(u8::from).collect(),
    })
}

fn code(identity: &Identity) -> String {
    let groups: Vec<_> = identity.as_bytes().chunks(4).map(hex).collect();
    groups.join(" ")
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn browser_event(event: link::Event) -> BrowserEvent {
    let (mut message, mut problem) = (Vec::new(), None);
    let news = match event {
        link::Event::Linked => BrowserNews::Linked,
        link::Event::Message(said) => {
            message = said;
            BrowserNews::Message
        }
        link::Event::Away => BrowserNews::Away,
        link::Event::Over(link::Ending::Closed) => BrowserNews::Closed,
        link::Event::Over(link::Ending::Gone) => BrowserNews::Gone,
        link::Event::Over(link::Ending::TooLong) => BrowserNews::Expired,
        link::Event::Over(link::Ending::Failed(error)) => {
            problem = Some(from_relay(&error));
            BrowserNews::Failed
        }
    };
    BrowserEvent {
        news,
        message,
        problem,
    }
}

fn unhex(text: &str) -> Result<Vec<u8>, Problem> {
    let byte = |pair: &[u8]| {
        let pair = std::str::from_utf8(pair).ok()?;
        u8::from_str_radix(pair, 16).ok()
    };
    let bytes: Option<Vec<u8>> = text.as_bytes().chunks(2).map(byte).collect();
    bytes.ok_or(Problem::Storage)
}

fn from_messenger(error: messenger::Error) -> Problem {
    match error {
        messenger::Error::Core(error) => from_core(error),
        messenger::Error::Relay(error) => from_relay(&error),
        messenger::Error::Dns(dns::Error::NoRecord) => Problem::NoRecord,
        messenger::Error::Dns(dns::Error::NotSigned) => Problem::NotSigned,
        messenger::Error::Dns(dns::Error::Unreachable) => Problem::DnsUnreachable,
        messenger::Error::InCall => Problem::InCall,
        messenger::Error::Closed => Problem::Storage,
    }
}

fn from_relay(error: &relay::Error) -> Problem {
    match error {
        relay::Error::WrongKey => Problem::WrongRelay,
        relay::Error::TooOld => Problem::OldRelay,
        relay::Error::Taken => Problem::NicknameTaken,
        error if error.is_refusal() => Problem::RelayBusy,
        _ => Problem::RelayUnreachable,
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
        Error::NotAllowed => Problem::NotAdmin,
        Error::AlreadyMember => Problem::AlreadyInGroup,
        Error::GroupFull => Problem::GroupFull,
        Error::LastAdmin => Problem::LastAdmin,
        Error::MustWait => Problem::MustWait,
        Error::OldMembers => Problem::OldMembers,
        Error::InvalidLockCode => Problem::InvalidCode,
        Error::AlreadyTalking => Problem::AlreadyTalking,
        Error::NoCompanies => Problem::NoCompanies,
        Error::NoCalls | Error::NotConnected => Problem::NoCalls,
        Error::TooLong => Problem::MessageTooLong,
        Error::NoFile => Problem::NoFile,
        Error::CannotAnswer => Problem::CannotAnswer,
        Error::TooLate => Problem::TooLate,
        Error::WrongKey => Problem::Locked,
        Error::NewerDatabase => Problem::NewerDatabase,
        Error::InvalidNickname => Problem::InvalidNickname,
        Error::InvalidRecovery => Problem::InvalidRecovery,
        Error::UnknownRecovery => Problem::UnknownRecovery,
        Error::NoUser => Problem::NoUser,
        Error::NotFirst => Problem::NotFirstDevice,
        Error::TooManyDevices => Problem::TooManyDevices,
        Error::WrongBackupKey => Problem::WrongBackupKey,
        Error::DamagedBackup => Problem::DamagedBackup,
        Error::InUseAlready => Problem::DeviceInUse,
        _ => Problem::Storage,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_domain_can_be_copied_from_the_address_bar() {
        for text in [
            "shop.example",
            " Shop.Example ",
            "https://shop.example/",
            "http://shop.example/a?b=https://c",
        ] {
            assert_eq!(parse_domain(text).unwrap().to_string(), "shop.example");
        }
        for text in ["", "shop", "https://", "a b.example", "192.0.2.1"] {
            assert!(parse_domain(text) == Err(Problem::InvalidDomain), "{text}");
        }
    }
}
