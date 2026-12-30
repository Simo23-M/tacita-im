/// Everything that can go wrong in the core.
///
/// Errors must never contain message contents, keys or full queue addresses,
/// because they may end up in logs.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    #[error("the address is not valid")]
    InvalidAddress,

    /// The bytes are not what was expected at all.
    #[error("the data is malformed")]
    Malformed,

    /// Well-formed data that failed a check: wrong key, altered, or replayed.
    #[error("the data was rejected")]
    Rejected,

    /// Probably sent by a newer version of Tacita.
    #[error("this kind of content is not supported")]
    Unsupported,

    #[error("the key package belongs to someone else")]
    WrongIdentity,

    #[error("the conversation does not exist on this device")]
    UnknownConversation,

    /// A local operation failed. Names the step, never the data.
    #[error("cryptographic operation failed: {0}")]
    Crypto(&'static str),

    /// Contacting another relay would show it this device's IP address (ADR 0007).
    #[error("the other side uses a different relay, which is not supported yet")]
    OtherRelay,

    #[error("the other side has not joined yet")]
    NotConnected,

    #[error("the other side has closed this chat")]
    Closed,

    #[error("only an administrator of the group can do this")]
    NotAllowed,

    #[error("already in this group, or waiting to be let in")]
    AlreadyMember,

    #[error("the group is full")]
    GroupFull,

    /// Without one nobody could ever change the group.
    #[error("choose another administrator first")]
    LastAdmin,

    /// It would not fit in what a relay accepts, and would wait forever.
    #[error("the message is too long")]
    TooLong,

    /// There is none, or it has not arrived.
    #[error("the file is not on this device")]
    NoFile,

    /// It is from before messages had an id, or has not left yet.
    #[error("this message cannot be answered or changed")]
    CannotAnswer,

    /// Those who have read it count on what it says. See [`EDITABLE`](crate::client::EDITABLE).
    #[error("this message can no longer be edited")]
    TooLate,

    #[error("the domain is not valid")]
    InvalidDomain,

    #[error(
        "a nickname has 3 to 32 letters without accents, digits or _, and begins with a letter"
    )]
    InvalidNickname,

    /// Too short, too long, or with a mistake.
    #[error("the recovery key is not valid")]
    InvalidRecovery,

    #[error("the relay has nothing for this recovery key")]
    UnknownRecovery,

    /// See ADR 0041.
    #[error("there is no user on the global relay")]
    NoUser,

    #[error("a code has from 4 to 32 digits")]
    InvalidLockCode,

    #[error("someone in the group has a version that would not understand")]
    OldMembers,

    /// Companies write only to those who write to them (ADR 0023).
    #[error("a company must wait for the other side to write")]
    MustWait,

    /// Writing to their public id again would only insist.
    #[error("there is already a chat with this person, or a request to them")]
    AlreadyTalking,

    #[error("too many requests are waiting for an answer")]
    TooMany,

    /// A group would let a company reach people who never chose it.
    #[error("companies cannot be in groups")]
    NoCompanies,

    /// Only two people can call each other, and neither can be a company (ADR 0028).
    #[error("calls are only between two people")]
    NoCalls,

    /// It has chats of its own, which would then belong to two people (ADR 0039).
    #[error("only a device without chats can become the device of someone else")]
    InUseAlready,

    /// Only the first can add or remove the others.
    #[error("this is not the first device of its owner")]
    NotFirst,

    #[error("there are too many devices")]
    TooManyDevices,

    #[error("the passphrase must not be empty")]
    EmptyPassphrase,

    /// SQLCipher cannot tell a wrong key from a damaged or unrelated file.
    #[error("wrong passphrase, or not a Tacita database")]
    WrongKey,

    #[error("the database is already open in another program")]
    InUse,

    #[error("the database was written by a newer version of Tacita")]
    NewerDatabase,

    /// Saved before relays had a key in their address (ADR 0011).
    #[error(
        "this conversation predates encrypted connections and cannot continue: \
         start a new one in another folder"
    )]
    OldConversation,

    /// The key is not the one of this file, or it is not a copy of the chats.
    #[error("the key does not open this file")]
    WrongBackupKey,

    /// It opens, but something in it is missing or has changed.
    #[error("the copy of the chats is damaged")]
    DamagedBackup,

    /// Reading or writing a file outside of the database.
    #[error("the file cannot be read or written ({0})")]
    File(std::io::ErrorKind),

    /// What was read from the database does not make sense.
    #[error("the database is damaged")]
    Damaged,

    /// Reading or writing failed, for example because the disk is full. Carries
    /// the SQLite result code, never the data.
    #[error("the database failed (SQLite code {0})")]
    Storage(i32),
}

impl Error {
    /// Whether an incoming envelope is itself to blame, so that trying it again
    /// later would be useless. Any other error is a problem of this device: the
    /// envelope must be kept. When adding a variant, choose with care, because a
    /// wrong `true` loses messages.
    pub(crate) fn blames_the_envelope(&self) -> bool {
        matches!(
            self,
            Self::InvalidAddress
                | Self::Malformed
                | Self::Rejected
                | Self::Unsupported
                | Self::OtherRelay
        )
    }
}

impl From<rusqlite::Error> for Error {
    fn from(error: rusqlite::Error) -> Self {
        use rusqlite::ErrorCode::{DatabaseBusy, DatabaseCorrupt, DatabaseLocked, NotADatabase};
        match error {
            rusqlite::Error::SqliteFailure(error, _) => match error.code {
                NotADatabase => Self::WrongKey,
                DatabaseBusy | DatabaseLocked => Self::InUse,
                DatabaseCorrupt => Self::Damaged,
                _ => Self::Storage(error.extended_code),
            },
            // A missing row or a value of the wrong type or length.
            _ => Self::Damaged,
        }
    }
}

impl From<std::io::Error> for Error {
    fn from(error: std::io::Error) -> Self {
        Self::File(error.kind())
    }
}

pub type Result<T> = std::result::Result<T, Error>;
