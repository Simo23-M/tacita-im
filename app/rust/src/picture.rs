//! Joins the pictures of the call to the devices, which belong to the system. See
//! `sound.rs`: it is the same, but the camera asks before it sends, and whoever draws comes
//! to take what has arrived.

use std::collections::VecDeque;
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use tacita_net::video::Picture;

use crate::sound;

/// Whoever is so late, about a second, must start again.
const MOST: usize = 20;
/// How long to wait for a picture before looking around.
const PATIENCE: Duration = Duration::from_millis(100);

/// What has arrived and has not been drawn yet.
struct Arrived {
    pictures: VecDeque<Picture>,
    /// Some were thrown away: the next must stand alone.
    broken: bool,
}

static ARRIVED: Mutex<Arrived> = Mutex::new(Arrived {
    pictures: VecDeque::new(),
    broken: true,
});
static CHANGED: Condvar = Condvar::new();

fn waiting() -> MutexGuard<'static, Arrived> {
    ARRIVED.lock().unwrap_or_else(PoisonError::into_inner)
}

pub fn arrived(picture: Picture) {
    let mut arrived = waiting();
    if arrived.pictures.len() >= MOST {
        arrived.pictures.clear();
        arrived.broken = true;
        drop(arrived);
        return ask_to_start_again();
    }
    if arrived.broken && picture.size.is_none() {
        return;
    }
    arrived.broken = false;
    arrived.pictures.push_back(picture);
    CHANGED.notify_one();
}

/// Says whether someone is going to [`take`] the pictures.
pub fn look(on: bool) {
    forget();
    if let Some(call) = sound::call() {
        call.look(on);
    }
}

pub fn film(on: bool) {
    if let Some(call) = sound::call() {
        call.film(on);
    }
}

fn forget() {
    let mut arrived = waiting();
    arrived.pictures.clear();
    arrived.broken = true;
}

/// What the camera must do now: see [`tacita_net::call::Call::next_picture`]. Zero for
/// nothing, or the rate, below zero if the picture must stand alone.
fn next() -> i32 {
    let order = sound::call().and_then(|call| call.next_picture());
    order.map_or(0, |order| {
        let rate = i32::try_from(order.rate).unwrap_or(i32::MAX);
        if order.key { -rate } else { rate }
    })
}

fn show(picture: Vec<u8>) {
    if let Some(call) = sound::call() {
        call.show(picture);
    }
}

/// Waits for a picture to draw, but not for long.
fn take() -> Option<Picture> {
    let arrived = waiting();
    let waited = CHANGED.wait_timeout_while(arrived, PATIENCE, |it| it.pictures.is_empty());
    let (mut arrived, _) = waited.unwrap_or_else(PoisonError::into_inner);
    arrived.pictures.pop_front()
}

/// The decoder could not go on.
fn start_again() {
    forget();
    ask_to_start_again();
}

fn ask_to_start_again() {
    if let Some(call) = sound::call() {
        call.start_again();
    }
}

/// For `video.cc`.
#[cfg(not(target_os = "android"))]
mod native {
    use std::{ptr, slice};

    #[unsafe(no_mangle)]
    pub extern "C" fn tacita_picture_next() -> i32 {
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
    pub unsafe extern "C" fn tacita_picture_take(data: *mut u8, room: usize) -> usize {
        let Some(picture) = super::take() else {
            return 0;
        };
        let picture = picture.data;
        if data.is_null() || picture.len() > room {
            super::start_again();
            return 0;
        }
        // SAFETY: the caller promises it, and there is enough room.
        unsafe { ptr::copy_nonoverlapping(picture.as_ptr(), data, picture.len()) };
        picture.len()
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn tacita_picture_start_again() {
        super::start_again();
    }
}

/// For `NativeVideo.kt`.
#[cfg(target_os = "android")]
mod native {
    use std::ptr;

    use jni::JNIEnv;
    use jni::objects::{JByteArray, JClass, JIntArray};
    use jni::sys::{jbyteArray, jint};

    #[unsafe(no_mangle)]
    pub extern "system" fn Java_im_tacita_app_NativeVideo_next(_: JNIEnv, _: JClass) -> jint {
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
        size: JIntArray,
    ) -> jbyteArray {
        let Some(picture) = super::take() else {
            return ptr::null_mut();
        };
        let (width, height) = picture.size.unwrap_or_default();
        // If it fails Kotlin sees the exception.
        let _ = env.set_int_array_region(&size, 0, &[width.into(), height.into()]);
        env.byte_array_from_slice(&picture.data)
            .map_or(ptr::null_mut(), JByteArray::into_raw)
    }

    #[unsafe(no_mangle)]
    pub extern "system" fn Java_im_tacita_app_NativeVideo_startAgain(_: JNIEnv, _: JClass) {
        super::start_again();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(number: u8, key: bool) -> Picture {
        Picture {
            data: vec![number],
            size: key.then_some((640, 480)),
        }
    }

    fn taken() -> Vec<u8> {
        std::iter::from_fn(take).map(|it| it.data[0]).collect()
    }

    /// One test, because there is one call.
    #[test]
    fn pictures_wait_to_be_drawn_but_not_too_many() {
        arrived(picture(1, false));
        arrived(picture(2, true));
        arrived(picture(3, false));
        assert_eq!(taken(), [2, 3], "the first needs what came before");
        for number in 0..=MOST as u8 {
            arrived(picture(number, false));
        }
        arrived(picture(100, false));
        assert_eq!(taken(), [0; 0]);
        arrived(picture(101, true));
        look(false);
        assert_eq!(taken(), [0; 0]);
        arrived(picture(102, true));
        start_again();
        arrived(picture(103, false));
        assert_eq!(taken(), [0; 0]);
        assert_eq!(next(), 0, "there is no call");
    }
}
