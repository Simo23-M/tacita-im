//! Tacita's core: protocol, storage and sync, with no user interface and no
//! network code.
//!
//! | Module | Responsibility |
//! |---|---|
//! | [`client`] | What apps use: one method, and one transaction, per action |
//! | [`store`] | The encrypted database |
//! | [`address`] | Where to deliver an envelope |
//! | [`mailbox`] | Sealing envelopes, so that the relay sees only the address |
//! | [`delivery`] | Resending and recognising repeats |
//! | [`device`] | Encrypted conversations (the only module that uses MLS) |
//! | [`content`] | What a decrypted message means |
//! | [`invite`] | Starting a conversation from a link or QR code |

pub mod address;
pub mod client;
pub mod content;
pub mod delivery;
pub mod device;
pub mod domain;
mod error;
mod hex;
pub mod invite;
pub mod mailbox;
mod random;
pub mod store;

pub use error::{Error, Result};
