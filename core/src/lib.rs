//! Tacita's core: protocol, storage and sync, with no user interface and no
//! network code. See `README.md` for the order in which to implement it.

pub mod address;
pub mod delivery;
pub mod device;
mod error;
pub mod invite;

pub use error::{Error, Result};
