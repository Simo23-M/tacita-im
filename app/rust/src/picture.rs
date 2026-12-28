//! Joins the pictures of the call to the devices, which belong to the system. See
//! `sound.rs`: it is the same, but the camera asks before it sends, and whoever draws comes
//! to take what has arrived.

use std::collections::VecDeque;
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use tacita_net::video::Picture;

use crate::sound;

/// Whoever is so late, about a second, must start again.
const MOST: usize = 20;
/// How long to wait for a picture before looking around.
const PATIENCE: Duration = Duration::from_millis(100);

/// The pictures of one person, that have arrived and have not been drawn yet.
struct Lane {
    /// Chosen by whoever draws, and never used again.
    number: i32,
    /// As in [`Update::Picture`](tacita_net::messenger::Update::Picture).
    from: u64,
    pictures: VecDeque<Picture>,
    /// Some were thrown away: the next must stand alone.
    broken: bool,
}

impl Lane {
    fn forget(&mut self) {
        self.pictures.clear();
        self.broken = true;
    }
}

static LANES: Mutex<Vec<Lane>> = Mutex::new(Vec::new());
static CHANGED: Condvar = Condvar::new();

fn lanes() -> MutexGuard<'static, Vec<Lane>> {
    LANES.lock().unwrap_or_else(PoisonError::into_inner)
}

pub fn arrived(from: u64, picture: Picture) {
    let mut lanes = lanes();
    let Some(lane) = lanes.iter_mut().find(|lane| lane.from == from) else {
        return;
    };
    if lane.pictures.len() >= MOST {
        lane.forget();
        drop(lanes);
        return ask_to_start_again(from);
    }
    if lane.broken && picture.size.is_none() {
        return;
    }
    lane.broken = false;
    lane.pictures.push_back(picture);
    CHANGED.notify_all();
}

/// Someone is going to [`take`] the pictures of a person from this lane.
pub fn look(number: i32, from: u64) {
    look_away(number);
    lanes().push(Lane {
        number,
        from,
        pictures: VecDeque::new(),
        broken: true,
    });
    if let Some(call) = sound::call() {
        call.look(from, true);
    }
}

pub fn look_away(number: i32) {
    let mut lanes = lanes();
    let lane = lanes.iter().position(|lane| lane.number == number);
    let from = lane.map(|index| lanes.swap_remove(index).from);
    drop(lanes);
    if let (Some(from), Some(call)) = (from, sound::call()) {
        call.look(from, false);
    }
}

/// What the camera must do now: see [`tacita_net::call::Call::next_picture`]. Zero for
/// nothing, or the longest side of the picture, in the highest 32 bits, and the rate in the
/// others. Below zero if the picture must stand alone.
fn next() -> i64 {
    let order = sound::call().and_then(|call| call.next_picture());
    order.map_or(0, |order| {
        let whole = i64::from(order.side) << 32 | i64::from(order.rate);
        if order.key { -whole } else { whole }
    })
}

fn show(picture: Vec<u8>) {
    if let Some(call) = sound::call() {
        call.show(picture);
    }
}

/// Waits for a picture to draw, but not for long.
fn take(number: i32) -> Option<Picture> {
    let deadline = Instant::now() + PATIENCE;
    let mut lanes = lanes();
    loop {
        let lane = lanes.iter_mut().find(|lane| lane.number == number);
        if let Some(picture) = lane.and_then(|lane| lane.pictures.pop_front()) {
            return Some(picture);
        }
        let left = deadline.checked_duration_since(Instant::now())?;
        let waited = CHANGED.wait_timeout(lanes, left);
        lanes = waited.unwrap_or_else(PoisonError::into_inner).0;
    }
}

/// The decoder could not go on.
fn start_again(number: i32) {
    let mut lanes = lanes();
    let Some(lane) = lanes.iter_mut().find(|lane| lane.number == number) else {
        return;
    };
    lane.forget();
    let from = lane.from;
    drop(lanes);
    ask_to_start_again(from);
}

fn ask_to_start_again(from: u64) {
    if let Some(call) = sound::call() {
        call.start_again(from);
    }
}

/// For `video.cc`.
#[cfg(not(target_os = "android"))]
mod native {
    use std::{ptr, slice};

    #[unsafe(no_mangle)]
    pub extern "C" fn tacita_picture_next() -> i64 {
        super::next()
    }

    /// # Safety
    ///
    /// `data` must point to `length` bytes, unless `length` is zero.
    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn tacita_picture_show(data: *const u8, length: usize) {
        if length > 0 && !data.is_null() {
            // SAFETY: the caller promises it.
            super::show(unsafe { slice::from_raw_parts(data, length) }.to_vec());
        }
    }

    /// Copies a picture into `data`, which has room for `room` bytes, and returns its
    /// length. Zero if none has arrived for a while.
    ///
    /// # Safety
    ///
    /// `data` must point to `room` bytes that nobody else uses meanwhile.
    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn tacita_picture_take(lane: i32, data: *mut u8, room: usize) -> usize {
        let Some(picture) = super::take(lane) else {
            return 0;
        };
        let picture = picture.data;
        if data.is_null() || picture.len() > room {
            super::start_again(lane);
            return 0;
        }
        // SAFETY: the caller promises it, and there is enough room.
        unsafe { ptr::copy_nonoverlapping(picture.as_ptr(), data, picture.len()) };
        picture.len()
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn tacita_picture_start_again(lane: i32) {
        super::start_again(lane);
    }
}

/// For `NativeVideo.kt`.
#[cfg(target_os = "android")]
mod native {
    use std::ptr;

    use jni::JNIEnv;
    use jni::objects::{JByteArray, JClass, JIntArray};
    use jni::sys::{jbyteArray, jint, jlong};

    #[unsafe(no_mangle)]
    pub extern "system" fn Java_im_tacita_app_NativeVideo_next(_: JNIEnv, _: JClass) -> jlong {
        super::next()
    }

    #[unsafe(no_mangle)]
    pub extern "system" fn Java_im_tacita_app_NativeVideo_show(
        env: JNIEnv,
        _class: JClass,
        picture: JByteArray,
    ) {
        if let Ok(picture) = env.convert_byte_array(&picture) {
            super::show(picture);
        }
    }

    /// Fills `size` with the width and height of a picture that stands alone.
    #[unsafe(no_mangle)]
    pub extern "system" fn Java_im_tacita_app_NativeVideo_take(
        env: JNIEnv,
        _class: JClass,
        lane: jint,
        size: JIntArray,
    ) -> jbyteArray {
        let Some(picture) = super::take(lane) else {
            return ptr::null_mut();
        };
        let (width, height) = picture.size.unwrap_or_default();
        // If it fails Kotlin sees the exception.
        let _ = env.set_int_array_region(&size, 0, &[width.into(), height.into()]);
        env.byte_array_from_slice(&picture.data)
            .map_or(ptr::null_mut(), JByteArray::into_raw)
    }

    #[unsafe(no_mangle)]
    pub extern "system" fn Java_im_tacita_app_NativeVideo_startAgain(
        _: JNIEnv,
        _: JClass,
        lane: jint,
    ) {
        super::start_again(lane);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(byte: u8, size: Option<(u16, u16)>) -> Picture {
        let data = vec![byte];
        Picture { data, size }
    }

    fn taken(lane: i32) -> Option<u8> {
        take(lane).map(|picture| picture.data[0])
    }

    #[test]
    fn each_person_has_a_lane() {
        look(1, 10);
        look(2, 20);
        let key = Some((640, 480));
        arrived(10, picture(1, None));
        assert_eq!(taken(1), None, "it does not stand alone");
        arrived(10, picture(2, key));
        arrived(20, picture(3, key));
        arrived(30, picture(4, key));
        arrived(10, picture(5, None));
        assert_eq!(taken(2), Some(3));
        assert_eq!([taken(1), taken(1)], [Some(2), Some(5)]);
        // Whoever cannot follow starts again, alone.
        start_again(1);
        for (from, byte) in [(10, 6), (20, 7)] {
            arrived(from, picture(byte, None));
        }
        assert_eq!((taken(1), taken(2)), (None, Some(7)));
        for _ in 0..=MOST {
            arrived(20, picture(8, None));
        }
        assert_eq!(taken(2), None);
        look_away(2);
        arrived(20, picture(9, key));
        assert_eq!(taken(2), None);
        look_away(1);
        look_away(1);
        assert!(lanes().is_empty());
    }
}
