//! The bridge between the Flutter app and the core. It only translates: rules
//! about messages belong in the core, and rules about the network in `net`.

pub mod api;
#[allow(clippy::all, clippy::pedantic, reason = "generated code")]
#[rustfmt::skip]
mod frb_generated;
mod picture;
mod sound;
mod troubles;
mod updates;
