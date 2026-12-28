//! The samples were made with ffmpeg, which wrote in them a place, a title and a date.

use tacita_media::{Error, Format, is_video, video, view, voice};

const OPUS: &[u8] = include_bytes!("samples/voice.ogg");
const AAC: &[u8] = include_bytes!("samples/voice.m4a");
const VIDEO: &[u8] = include_bytes!("samples/video.mp4");

/// 2 January 2026, 03:04:05, in seconds since 1904, as MP4 counts them.
const WHEN: u32 = 1_767_323_045 + 2_082_844_800;

fn has(data: &[u8], what: &[u8]) -> bool {
    data.windows(what.len()).any(|part| part == what)
}

#[test]
fn a_voice_forgets_where_and_when() {
    for secret in [b"+45.4642".as_slice(), b"SECRET", &WHEN.to_be_bytes()] {
        assert!(has(AAC, secret));
        let sent = voice(AAC.to_vec(), &[1, 2]).unwrap();
        assert!(!has(&sent.data, secret));
    }
    let sent = voice(AAC.to_vec(), &[1, 2]).unwrap();
    assert!(sent.format == Format::M4a && sent.data.len() == AAC.len());
    // The sound itself is still there.
    let sound = AAC.windows(4).position(|name| name == b"mdat").unwrap();
    assert!(has(&sent.data, &AAC[sound..sound + 1000]));
}

#[test]
fn a_voice_in_opus_leaves_as_it_is() {
    let sent = voice(OPUS.to_vec(), &[]).unwrap();
    assert!(sent.format == Format::Ogg && sent.data == OPUS);
    assert!(sent.preview.is_empty());
}

#[test]
fn a_video_forgets_where_and_when() {
    let sent = video(VIDEO.to_vec(), 64, 48, vec![200; 64 * 48 * 4]).unwrap();
    for secret in [b"+45.4642".as_slice(), &WHEN.to_be_bytes(), b"VideoHandler"] {
        assert!(has(VIDEO, secret) && !has(&sent.data, secret));
    }
    assert!(sent.format == Format::Mp4 && sent.data.len() == VIDEO.len());
    assert_eq!((sent.width, sent.height), (64, 48));
    let shown = view(&sent.preview, 100).unwrap();
    assert_eq!((shown.width, shown.height), (64, 48));
}

#[test]
fn what_is_not_a_video_is_refused() {
    assert!(is_video(VIDEO) && !is_video(OPUS) && !is_video(b""));
    // Photos of some phones use the same container.
    let mut photo = VIDEO.to_vec();
    let tracks = VIDEO.windows(4).position(|name| name == b"moov").unwrap();
    photo[tracks..tracks + 4].copy_from_slice(b"meta");
    assert!(!is_video(&photo));
    let mut other = VIDEO.to_vec();
    other[4..8].copy_from_slice(b"what");
    assert!(!is_video(&other));
    let mut pieces = VIDEO.to_vec();
    let more = VIDEO.windows(4).position(|name| name == b"free").unwrap();
    pieces[more..more + 4].copy_from_slice(b"moof");
    for data in [photo, other, pieces, AAC.to_vec(), OPUS.to_vec()] {
        assert!(video(data, 1, 1, vec![0; 4]).is_err());
    }
    // As many pixels as it says.
    assert!(video(VIDEO.to_vec(), 2, 2, vec![0; 4]).is_err());
}

#[test]
fn what_is_not_a_voice_is_refused() {
    let mut vorbis = OPUS.to_vec();
    vorbis[28..36].copy_from_slice(b"\x01vorbis\0");
    let mut position = AAC.to_vec();
    let kind = AAC.windows(4).position(|name| name == b"soun").unwrap();
    position[kind..kind + 4].copy_from_slice(b"meta");
    for data in [
        Vec::new(),
        vorbis,
        VIDEO.to_vec(),
        position,
        b"hello".to_vec(),
    ] {
        assert_eq!(voice(data, &[]).err(), Some(Error::Unreadable));
    }
}

#[test]
fn broken_recordings_never_panic() {
    for file in [OPUS, AAC, VIDEO] {
        for length in 0..file.len().min(3000) {
            let _ = voice(file[..length].to_vec(), &[]);
            let _ = is_video(&file[..length]);
        }
        let start = file.len() - file.len().min(2500);
        for at in start..file.len() {
            for value in [0, 1, 0x7f, 0xff] {
                let mut bad = file.to_vec();
                bad[at] = value;
                let _ = voice(bad, &[]);
            }
        }
    }
}
