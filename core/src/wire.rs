//! Writing and reading what only Tacita's own devices and files see: numbers of eight bytes,
//! and everything else after its length.

use crate::content::MessageId;
use crate::device::{ConversationId, Identity};
use crate::{Error, Result};

#[derive(Default)]
pub(crate) struct Writer(pub Vec<u8>);

impl Writer {
    pub fn byte(&mut self, byte: u8) {
        self.0.push(byte);
    }

    pub fn flag(&mut self, flag: bool) {
        self.byte(u8::from(flag));
    }

    pub fn number(&mut self, number: u64) {
        self.0.extend(number.to_be_bytes());
    }

    pub fn bytes(&mut self, bytes: &[u8]) {
        let length = u32::try_from(bytes.len()).expect("everything has a limit");
        self.0.extend(length.to_be_bytes());
        self.0.extend(bytes);
    }

    pub fn optional(&mut self, bytes: Option<&[u8]>) {
        self.flag(bytes.is_some());
        if let Some(bytes) = bytes {
            self.bytes(bytes);
        }
    }

    pub fn about(&mut self, kind: u8, id: &ConversationId) {
        self.byte(kind);
        self.bytes(id.as_bytes());
    }

    pub fn message(&mut self, kind: u8, id: &ConversationId, message: MessageId) {
        self.about(kind, id);
        self.bytes(&message.to_bytes());
    }
}

pub(crate) struct Reader<'a>(pub &'a [u8]);

impl<'a> Reader<'a> {
    pub fn byte(&mut self) -> Result<u8> {
        let (&byte, rest) = self.0.split_first().ok_or(Error::Malformed)?;
        self.0 = rest;
        Ok(byte)
    }

    pub fn flag(&mut self) -> Result<bool> {
        match self.byte()? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(Error::Malformed),
        }
    }

    pub fn number(&mut self) -> Result<u64> {
        let (number, rest) = self.0.split_first_chunk().ok_or(Error::Malformed)?;
        self.0 = rest;
        Ok(u64::from_be_bytes(*number))
    }

    pub fn bytes(&mut self) -> Result<&'a [u8]> {
        let (length, rest) = self.0.split_first_chunk().ok_or(Error::Malformed)?;
        let length = usize::try_from(u32::from_be_bytes(*length)).map_err(|_| Error::Malformed)?;
        let (bytes, rest) = rest.split_at_checked(length).ok_or(Error::Malformed)?;
        self.0 = rest;
        Ok(bytes)
    }

    pub fn optional(&mut self) -> Result<Option<&'a [u8]>> {
        match self.flag()? {
            true => self.bytes().map(Some),
            false => Ok(None),
        }
    }

    pub fn text(&mut self) -> Result<&'a str> {
        std::str::from_utf8(self.bytes()?).map_err(|_| Error::Malformed)
    }

    pub fn owned_text(&mut self) -> Result<String> {
        self.text().map(str::to_owned)
    }

    pub fn id(&mut self) -> Result<ConversationId> {
        Ok(ConversationId::from_bytes(self.bytes()?.to_vec()))
    }

    pub fn identity(&mut self) -> Result<Identity> {
        Ok(Identity::from_bytes(self.bytes()?))
    }

    pub fn message(&mut self) -> Result<MessageId> {
        read_id(self.bytes()?)
    }

    pub fn end(&self) -> Result<()> {
        match self.0 {
            [] => Ok(()),
            _ => Err(Error::Malformed),
        }
    }
}

pub(crate) fn read_id(bytes: &[u8]) -> Result<MessageId> {
    let bytes = bytes.try_into().map_err(|_| Error::Malformed)?;
    Ok(MessageId::from_bytes(bytes))
}
