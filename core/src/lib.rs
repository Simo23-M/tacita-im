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
//! | [`act`] | What is done with a message that is already there |
//! | [`extras`] | What a message says besides its text or its file |
//! | [`media`] | Files too large for a message, in encrypted parts |
//! | [`call`] | What protects a call |
//! | [`group_call`] | What protects a call in a group |
//! | [`invite`] | Starting a conversation from a link or QR code |
//! | [`backup`] | A copy of the chats in a file |
//! | [`nickname`], [`recovery`] | What the global relay keeps for a person |
//! | `request` | What someone without an invite sends to a public id |
//! | `sync` | What the devices of one person tell each other |

pub mod act;
pub mod address;
pub mod backup;
pub mod call;
pub mod client;
pub mod content;
pub mod delivery;
pub mod device;
pub mod domain;
mod error;
pub mod extras;
pub mod group_call;
mod hash;
mod hex;
pub mod invite;
pub mod mailbox;
pub mod media;
pub mod nickname;
pub mod poll;
mod random;
pub mod recovery;
mod request;
mod secret_box;
pub mod store;
mod sync;
mod wire;

pub use error::{Error, Result};
pub use request::MAX_REQUEST;
