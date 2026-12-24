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
}

pub type Result<T> = std::result::Result<T, Error>;
