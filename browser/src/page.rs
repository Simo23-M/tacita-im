//! What JavaScript, and through it Dart, can call.

use js_sys::{Array, Uint8Array};
use wasm_bindgen::prelude::*;

use crate::{Browser, Error, Received};

/// What [`Channel::receive`] returns first, before the bytes if any.
#[wasm_bindgen]
#[derive(Clone, Copy)]
pub enum Kind {
    Nothing = 0,
    Reply = 1,
    Linked = 2,
    Message = 3,
}

#[wasm_bindgen]
pub struct Channel(Browser);

#[wasm_bindgen]
impl Channel {
    #[wasm_bindgen(constructor)]
    pub fn new(relay: &[u8]) -> Result<Self, JsError> {
        let relay = relay.try_into().map_err(|_| Error::InvalidCode)?;
        Ok(Self(Browser::new(relay)?))
    }

    /// The text of the QR code.
    pub fn code(&self) -> String {
        self.0.code().to_string()
    }

    /// In hexadecimal.
    pub fn room(&self) -> String {
        let room = self.0.code().room();
        room.iter().map(|byte| format!("{byte:02x}")).collect()
    }

    pub fn enter(&mut self) -> Vec<u8> {
        self.0.enter()
    }

    /// A pair: a [`Kind`] and its bytes. After [`Kind::Linked`] and [`Kind::Reply`] they are
    /// to be sent back.
    pub fn receive(&mut self, packet: &[u8]) -> Result<Array, JsError> {
        let (kind, bytes) = match self.0.receive(packet)? {
            Received::Nothing => (Kind::Nothing, Vec::new()),
            Received::Reply(packet) => (Kind::Reply, packet),
            Received::Linked => (Kind::Linked, self.0.proof()?),
            Received::Message(message) => (Kind::Message, message),
        };
        Ok(Array::of2(
            &JsValue::from(kind as u32),
            &Uint8Array::from(&bytes[..]),
        ))
    }

    /// The packets of a message.
    pub fn seal(&mut self, message: &[u8]) -> Result<Vec<Uint8Array>, JsError> {
        let packets = self.0.seal(message)?;
        Ok(packets
            .iter()
            .map(|packet| Uint8Array::from(&packet[..]))
            .collect())
    }
}

/// The squares of a QR code, row by row: one is dark. As many as its side multiplied by
/// itself.
#[wasm_bindgen]
pub fn squares(text: &str) -> Vec<u8> {
    let code = tacita_qr::Code::new(text);
    code.map_or_else(Vec::new, |code| {
        code.squares().iter().map(|&dark| u8::from(dark)).collect()
    })
}
