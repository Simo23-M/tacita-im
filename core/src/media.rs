//! Photos, recordings and anything else too large for an envelope. See ADR 0024.
//!
//! A file is cut into parts. Each is encrypted under a key and an address of its own, all
//! derived from one random key, and left on the relay. That key travels in the chat
//! together with what the file is, so only those in the chat can find or read the parts.

use std::num::NonZeroU8;

use openmls::prelude::OpenMlsCrypto as _;
use openmls_rust_crypto::RustCrypto;
use openmls_traits::types::{AeadType, HashType};

use crate::content::visible;
use crate::random::random_bytes;
use crate::{Error, Result};

/// Largest file, in bytes.
pub const MAX_FILE: u64 = 64 * 1024 * 1024;
/// How much of a file is in each part.
pub const PART: usize = 512 * 1024;
/// The last part is padded to one of a few sizes, from this one up to [`PART`].
const SMALLEST_PART: usize = 16 * 1024;

/// Largest preview, in bytes: it travels in the envelope.
pub const MAX_PREVIEW: usize = 16 * 1024;
/// Longest text that goes with a file, in bytes.
pub const MAX_CAPTION: usize = 4 * 1024;
/// Longest name of a file, in bytes.
const MAX_FILE_NAME: usize = 200;
/// Longest side of a picture, in pixels.
const MAX_SIDE: u16 = 8192;

/// How to show a file.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Photo,
    /// Moves and repeats, without sound.
    Animation,
    /// Without a frame, and others can keep it for themselves.
    Sticker,
    Video,
    Voice,
    /// A short video of whoever sends it, shown as a circle.
    VideoNote,
    /// Any other file, as it is. It has a name, and is never shown nor opened here.
    Document,
}

/// How a file is written. The sender only chooses among these, so that nobody can make
/// the other device try some forgotten decoder.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Format {
    Jpeg,
    Png,
    Gif,
    Webp,
    /// H.264 and AAC.
    Mp4,
    /// AAC alone, in the same container.
    M4a,
    /// Opus.
    Ogg,
    /// Nobody has looked. Only for documents.
    Unknown,
}

/// For how long a photo that can be opened only once stays on the screen.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Viewing {
    UntilClosed,
    Seconds(NonZeroU8),
}

impl Viewing {
    /// Zero stands for no limit.
    pub fn from_seconds(seconds: u8) -> Self {
        NonZeroU8::new(seconds).map_or(Self::UntilClosed, Self::Seconds)
    }

    pub fn seconds(self) -> u8 {
        match self {
            Self::UntilClosed => 0,
            Self::Seconds(seconds) => seconds.get(),
        }
    }
}

/// Their positions are their numbers: only ever add to the end.
const KINDS: [Kind; 7] = [
    Kind::Photo,
    Kind::Animation,
    Kind::Sticker,
    Kind::Video,
    Kind::Voice,
    Kind::VideoNote,
    Kind::Document,
];
const FORMATS: [Format; 8] = [
    Format::Jpeg,
    Format::Png,
    Format::Gif,
    Format::Webp,
    Format::Mp4,
    Format::M4a,
    Format::Ogg,
    Format::Unknown,
];

impl Format {
    /// How it is written in messages and in the database.
    pub(crate) fn number(self) -> u8 {
        let position = FORMATS.iter().position(|&format| format == self);
        position.expect("the list is complete") as u8
    }

    pub(crate) fn from_number(number: u8) -> Option<Self> {
        FORMATS.get(usize::from(number)).copied()
    }
}

impl Kind {
    pub(crate) fn number(self) -> u8 {
        let position = KINDS.iter().position(|&kind| kind == self);
        position.expect("the list is complete") as u8
    }

    pub(crate) fn from_number(number: u8) -> Option<Self> {
        KINDS.get(usize::from(number)).copied()
    }

    fn allows(self, format: Format) -> bool {
        use Format::{Gif, Jpeg, M4a, Mp4, Ogg, Png, Unknown, Webp};
        match self {
            Self::Photo => matches!(format, Jpeg | Png | Webp),
            Self::Animation => matches!(format, Gif | Webp),
            Self::Sticker => matches!(format, Png | Gif | Webp),
            Self::Video | Self::VideoNote => format == Mp4,
            Self::Voice => matches!(format, M4a | Ogg),
            Self::Document => format == Unknown,
        }
    }
}

/// What a file is, without the file.
#[derive(Clone, PartialEq, Eq)]
pub struct About {
    pub kind: Kind,
    pub format: Format,
    /// In pixels. Zero if there is nothing to see.
    pub width: u16,
    pub height: u16,
    /// In milliseconds. Zero if it does not last.
    pub duration: u32,
    /// Something to show before the file arrives: a tiny JPEG, or for a voice how loud it
    /// is over time, one byte each. May be empty.
    pub preview: Vec<u8>,
    /// What the sender writes with it. May be empty.
    pub caption: String,
    /// Of a document, as from [`file_name`]. Empty for everything else.
    pub name: String,
}

impl About {
    /// Whoever sends a file and whoever receives it both check this.
    fn check(&self) -> Result<()> {
        let visible = (1..=MAX_SIDE).contains(&self.width) && (1..=MAX_SIDE).contains(&self.height);
        let sides_fit = match self.kind {
            Kind::Voice | Kind::Document => self.width == 0 && self.height == 0,
            _ => visible,
        };
        let named = match self.kind {
            Kind::Document => {
                self.preview.is_empty() && file_name(&self.name).as_ref() == Some(&self.name)
            }
            _ => self.name.is_empty(),
        };
        if !sides_fit || !named || !self.kind.allows(self.format) {
            return Err(Error::Malformed);
        }
        if self.preview.len() > MAX_PREVIEW || self.caption.len() > MAX_CAPTION {
            return Err(Error::TooLong);
        }
        Ok(())
    }

    /// Whether it can be sent to be opened once: a photo, and nothing that would remain
    /// after it or tell what it is before.
    pub(crate) fn check_once(&self) -> Result<()> {
        match self {
            Self {
                kind: Kind::Photo,
                preview,
                caption,
                ..
            } if preview.is_empty() && caption.is_empty() => Ok(()),
            _ => Err(Error::Malformed),
        }
    }
}

/// Makes the name of a file safe to show and to save under: without folders, and without
/// characters that hide how it ends. `None` if nothing remains.
pub fn file_name(name: &str) -> Option<String> {
    let name = name.rsplit(['/', '\\']).next().unwrap_or_default();
    let name: String = visible(name)
        .map(|c| match c {
            ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
            c => c,
        })
        .collect();
    // Some systems ignore those at the end, so that it would be another name.
    let name = name.trim().trim_end_matches(['.', ' ']);
    let mut name = name.to_owned();
    if name.len() > MAX_FILE_NAME {
        // What says what it is, is at the end.
        let end = name.rfind('.').map_or("", |dot| &name[dot..]).to_owned();
        let end = if end.len() > 16 { "" } else { &end };
        let start = name.floor_char_boundary(MAX_FILE_NAME - end.len());
        name = format!("{}{end}", name[..start].trim_end());
    }
    (!name.is_empty()).then_some(name)
}

/// A file in a message: what it is, and how to get it.
#[derive(Clone, PartialEq, Eq)]
pub struct Media {
    pub about: About,
    /// In bytes, at least one.
    size: u64,
    pub(crate) key: FileKey,
    /// Lets the only recipient erase the parts from the relay once it has them. Missing in
    /// groups, where one member could erase them before the others have read them.
    pub(crate) erase: Option<EraseKey>,
}

impl Media {
    /// Describes a new file. `shared` if several people will read it.
    pub(crate) fn new(about: About, size: u64, shared: bool) -> Result<(Self, EraseKey)> {
        about.check()?;
        if size == 0 {
            return Err(Error::Malformed);
        }
        if size > MAX_FILE {
            return Err(Error::TooLong);
        }
        let erase = EraseKey(random_bytes()?);
        let media = Self {
            about,
            size,
            key: FileKey(random_bytes()?),
            erase: (!shared).then_some(erase),
        };
        Ok((media, erase))
    }

    pub fn size(&self) -> u64 {
        self.size
    }

    /// Kind, format, sides, duration, size, key, erase key or zeros, length of the preview,
    /// preview, caption. A document has its name where the others have the preview.
    pub(crate) fn encode(&self) -> Vec<u8> {
        let first = match self.about.kind {
            Kind::Document => self.about.name.as_bytes(),
            _ => &self.about.preview,
        };
        let length = u16::try_from(first.len()).expect("checked");
        [
            &[self.about.kind.number(), self.about.format.number()][..],
            &self.about.width.to_be_bytes(),
            &self.about.height.to_be_bytes(),
            &self.about.duration.to_be_bytes(),
            &self.size.to_be_bytes(),
            &self.key.0,
            &self.erase.map_or([0; 16], |key| key.0),
            &length.to_be_bytes(),
            first,
            self.about.caption.as_bytes(),
        ]
        .concat()
    }

    pub(crate) fn decode(bytes: &[u8]) -> Result<Self> {
        let mut rest = bytes;
        let [kind, format] = take(&mut rest)?;
        let mut about = About {
            // Perhaps added by a later version.
            kind: Kind::from_number(kind).ok_or(Error::Unsupported)?,
            format: Format::from_number(format).ok_or(Error::Unsupported)?,
            width: u16::from_be_bytes(take(&mut rest)?),
            height: u16::from_be_bytes(take(&mut rest)?),
            duration: u32::from_be_bytes(take(&mut rest)?),
            preview: Vec::new(),
            caption: String::new(),
            name: String::new(),
        };
        let size = u64::from_be_bytes(take(&mut rest)?);
        let key = FileKey(take(&mut rest)?);
        let erase = Some(EraseKey(take(&mut rest)?)).filter(|key| key.0 != [0; 16]);
        let length = u16::from_be_bytes(take(&mut rest)?);
        let (first, caption) = rest
            .split_at_checked(length.into())
            .ok_or(Error::Malformed)?;
        let text = |bytes: &[u8]| String::from_utf8(bytes.to_vec()).map_err(|_| Error::Malformed);
        match about.kind {
            Kind::Document => about.name = text(first)?,
            _ => about.preview = first.to_vec(),
        }
        about.caption = text(caption)?;
        about.check().map_err(|_| Error::Malformed)?;
        if !(1..=MAX_FILE).contains(&size) {
            return Err(Error::Malformed);
        }
        Ok(Self {
            about,
            size,
            key,
            erase,
        })
    }
}

fn take<const N: usize>(bytes: &mut &[u8]) -> Result<[u8; N]> {
    let (first, rest) = bytes.split_first_chunk().ok_or(Error::Malformed)?;
    *bytes = rest;
    Ok(*first)
}

/// Where a part is on the relay. Only those who have the key of the file can compute it.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct PartId([u8; 16]);

impl PartId {
    pub fn to_bytes(self) -> [u8; 16] {
        self.0
    }
}

/// Lets the relay erase the parts of a file before they expire.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct EraseKey(pub(crate) [u8; 16]);

impl EraseKey {
    pub fn to_bytes(self) -> [u8; 16] {
        self.0
    }
}

/// The key of one file. Deliberately without `Debug`.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct FileKey(pub(crate) [u8; 32]);

const PART_ID_LEN: usize = 16;
const AEAD_KEY_LEN: usize = 32;
/// Every key encrypts one part, always the same, so there is nothing to tell apart.
const NONCE: [u8; 12] = [0; 12];

impl FileKey {
    /// The address and the key of a part.
    fn derive(&self, number: u32) -> Result<(PartId, Vec<u8>)> {
        let info = [&b"tacita file v1"[..], &number.to_be_bytes()].concat();
        let secret = RustCrypto::default()
            .hkdf_expand(
                HashType::Sha2_256,
                &self.0,
                &info,
                PART_ID_LEN + AEAD_KEY_LEN,
            )
            .map_err(|_| Error::Crypto("derive the key of a part"))?;
        let (id, key) = secret
            .as_slice()
            .split_first_chunk()
            .ok_or(Error::Crypto("derive the key of a part"))?;
        Ok((PartId(*id), key.to_vec()))
    }

    pub fn part_id(&self, number: u32) -> Result<PartId> {
        self.derive(number).map(|(id, _)| id)
    }

    /// Encrypts a part. The same part always gives the same result, so it can be sent
    /// again.
    pub fn seal(&self, number: u32, part: &[u8]) -> Result<(PartId, Vec<u8>)> {
        let (id, key) = self.derive(number)?;
        let mut padded = part.to_vec();
        padded.resize(padded_len(part.len()), 0);
        let sealed = RustCrypto::default()
            .aead_encrypt(AeadType::ChaCha20Poly1305, &key, &padded, &NONCE, &[])
            .map_err(|_| Error::Crypto("encrypt a part"))?;
        Ok((id, sealed))
    }

    /// Decrypts a part that must have `len` bytes.
    pub fn open(&self, number: u32, len: usize, sealed: &[u8]) -> Result<Vec<u8>> {
        let (_, key) = self.derive(number)?;
        let mut part = RustCrypto::default()
            .aead_decrypt(AeadType::ChaCha20Poly1305, &key, sealed, &NONCE, &[])
            .map_err(|_| Error::Rejected)?;
        if part.len() != padded_len(len) {
            return Err(Error::Rejected);
        }
        part.truncate(len);
        Ok(part)
    }
}

/// How many parts a file of this size has.
pub(crate) fn parts(size: u64) -> u32 {
    u32::try_from(size.div_ceil(PART as u64)).expect("files have a maximum size")
}

/// How many bytes of the file are in a part.
pub(crate) fn part_len(size: u64, number: u32) -> usize {
    let before = u64::from(number) * PART as u64;
    size.saturating_sub(before).min(PART as u64) as usize
}

fn padded_len(len: usize) -> usize {
    len.next_power_of_two().clamp(SMALLEST_PART, PART)
}

#[cfg(test)]
pub(crate) fn photo() -> About {
    About {
        kind: Kind::Photo,
        format: Format::Jpeg,
        width: 640,
        height: 480,
        duration: 0,
        preview: vec![1, 2, 3],
        caption: "Ciao 🌊".into(),
        name: String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_description_survives_a_round_trip() {
        for kind in KINDS {
            for format in FORMATS {
                let mut about = About {
                    kind,
                    format,
                    duration: 70_000,
                    ..photo()
                };
                if matches!(kind, Kind::Voice | Kind::Document) {
                    (about.width, about.height) = (0, 0);
                }
                if kind == Kind::Document {
                    about.preview.clear();
                    about.name = "Orario 2027.pdf".into();
                }
                let media = Media::new(about, 5, format == Format::Ogg);
                assert_eq!(media.is_ok(), kind.allows(format));
                if let Ok((media, _)) = media {
                    assert!(Media::decode(&media.encode()) == Ok(media));
                }
            }
        }
    }

    #[test]
    fn what_makes_no_sense_is_refused() {
        let error = |about: About, size| Media::new(about, size, false).err();
        assert_eq!(error(photo(), 0), Some(Error::Malformed));
        assert_eq!(error(photo(), MAX_FILE), None);
        assert_eq!(error(photo(), MAX_FILE + 1), Some(Error::TooLong));
        let long = About {
            caption: "a".repeat(MAX_CAPTION + 1),
            ..photo()
        };
        assert_eq!(error(long, 5), Some(Error::TooLong));
        let heavy = About {
            preview: vec![0; MAX_PREVIEW + 1],
            ..photo()
        };
        assert_eq!(error(heavy, 5), Some(Error::TooLong));

        // The same from someone with a modified app.
        let (media, _) = Media::new(photo(), 5, false).unwrap();
        let good = media.encode();
        let with = |at: usize, bytes: &[u8]| {
            let mut bad = good.clone();
            bad[at..at + bytes.len()].copy_from_slice(bytes);
            Media::decode(&bad).err()
        };
        assert_eq!(with(0, &[99]), Some(Error::Unsupported));
        assert_eq!(with(1, &[99]), Some(Error::Unsupported));
        assert_eq!(with(1, &[4]), Some(Error::Malformed), "a photo in MP4");
        assert_eq!(with(2, &[0, 0]), Some(Error::Malformed), "no width");
        assert_eq!(with(4, &[255, 0]), Some(Error::Malformed), "too high");
        assert_eq!(with(10, &[0; 8]), Some(Error::Malformed), "empty");
        assert_eq!(with(10, &[1]), Some(Error::Malformed), "enormous");
        assert_eq!(with(66, &[255, 255]), Some(Error::Malformed), "preview");
        for length in 0..68 {
            assert_eq!(Media::decode(&good[..length]).err(), Some(Error::Malformed));
        }
    }

    #[test]
    fn names_of_files_are_safe() {
        let name = |name: &str| file_name(name).unwrap_or_default();
        assert_eq!(name("orario 2027.pdf"), "orario 2027.pdf");
        assert_eq!(name("../../etc/passwd"), "passwd");
        assert_eq!(name("C:\\Users\\ann\\a.txt"), "a.txt");
        assert_eq!(name("foto\u{202e}gpj.exe"), "fotogpj.exe");
        assert_eq!(name("a\nb\u{200b}: c?.pdf . "), "ab_ c_.pdf");
        assert_eq!(name(".profile"), ".profile");
        for empty in ["", "  ", "..", "a/", "\u{200b}"] {
            assert_eq!(file_name(empty), None, "{empty}");
        }
        let long = name(&format!("{}.pdf", "é".repeat(300)));
        assert_eq!(long.len(), MAX_FILE_NAME);
        assert!(long.ends_with("é.pdf"));
        let odd = name(&format!("a.{}", "b".repeat(300)));
        assert_eq!(odd.len(), MAX_FILE_NAME);
        // Whoever receives it checks that this has been done.
        for safe in [long, odd] {
            assert_eq!(file_name(&safe), Some(safe));
        }

        let document = |name: &str| About {
            kind: Kind::Document,
            format: Format::Unknown,
            width: 0,
            height: 0,
            duration: 0,
            preview: Vec::new(),
            caption: String::new(),
            name: name.into(),
        };
        assert!(Media::new(document("a.pdf"), 5, false).is_ok());
        for bad in ["", "../a.pdf", "a\u{202e}.pdf"] {
            assert!(Media::new(document(bad), 5, false).is_err());
        }
        let named = About {
            name: "a.jpg".into(),
            ..photo()
        };
        assert!(Media::new(named, 5, false).is_err());
    }

    #[test]
    fn parts_open_only_in_their_place() {
        let key = FileKey([7; 32]);
        let (first, sealed) = key.seal(0, b"part").unwrap();
        assert_eq!(key.open(0, 4, &sealed), Ok(b"part".to_vec()));
        assert_eq!(key.open(1, 4, &sealed), Err(Error::Rejected));
        let other = FileKey([8; 32]);
        assert_eq!(other.open(0, 4, &sealed), Err(Error::Rejected));
        // Longer than what was padded.
        let (_, long) = key.seal(0, &[1; SMALLEST_PART + 1]).unwrap();
        assert_eq!(key.open(0, 4, &long), Err(Error::Rejected));
        let mut altered = sealed.clone();
        altered[2] ^= 1;
        assert_eq!(key.open(0, 4, &altered), Err(Error::Rejected));

        assert!(first == key.part_id(0).unwrap());
        assert!(first != key.part_id(1).unwrap());
        assert!(first != other.part_id(0).unwrap());
    }

    #[test]
    fn sizes_say_little() {
        let sealed = |len| FileKey([7; 32]).seal(0, &vec![1; len]).unwrap().1.len();
        assert_eq!(sealed(1), sealed(SMALLEST_PART));
        assert_eq!(sealed(300_000), sealed(PART));
        assert_eq!(sealed(PART), PART + 16);

        let size = 2 * PART as u64 + 3;
        assert_eq!(parts(size), 3);
        let lengths = [0, 1, 2, 3].map(|number| part_len(size, number));
        assert_eq!(lengths, [PART, PART, 3, 0]);
        assert_eq!((parts(1), parts(PART as u64)), (1, 1));
    }
}
