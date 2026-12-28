//! Joins the sound of the call to the devices, which belong to the system.
//!
//! Kotlin and C++ open the microphone and the speaker, and call the functions at the end
//! of this file from threads of their own. Nothing passes through Dart, which would add
//! delays. Without a call the speaker gets silence, and what the microphone hears is
//! thrown away.

use std::sync::{Arc, PoisonError, RwLock, Weak};

use tacita_net::call::{Call, Phase};
use tacita_net::messenger::{AnyCall, CallStatus, Messenger};
use tacita_voice::{Sound, Tone};

/// The call that the devices serve now.
static CURRENT: RwLock<Option<Arc<CallSound>>> = RwLock::new(None);

struct CallSound {
    sound: Sound,
    messenger: Weak<Messenger>,
}

impl CallSound {
    fn call(&self) -> Option<AnyCall> {
        self.messenger.upgrade()?.active_call()
    }
}

fn current() -> Option<Arc<CallSound>> {
    let current = CURRENT.read().unwrap_or_else(PoisonError::into_inner);
    current.clone()
}

/// The call that the devices serve now, if it can have pictures.
pub fn call() -> Option<Call> {
    current()?.call()?.pair()
}

fn replace(sound: Option<Arc<CallSound>>) {
    *CURRENT.write().unwrap_or_else(PoisonError::into_inner) = sound;
}

/// Prepares the sound when a call starts, and forgets it when it ends.
pub fn follow(status: &CallStatus, messenger: &Weak<Messenger>) {
    if matches!(status.state.phase, Phase::Ended(_)) {
        return replace(None);
    }
    // Each call starts from nothing, also if it takes the place of another. Whoever is
    // called hears of it when it rings.
    let begins = match status.state.phase {
        Phase::Reaching => true,
        Phase::Ringing => !status.outgoing,
        _ => false,
    };
    if begins || current().is_none() {
        // Android has an echo canceller that knows the phone. Two would disturb each other.
        let Ok(sound) = Sound::new(!cfg!(target_os = "android")) else {
            return replace(None);
        };
        replace(Some(Arc::new(CallSound {
            sound,
            messenger: messenger.clone(),
        })));
    }
    if let Some(current) = current() {
        current.sound.set_tone(match status.state.phase {
            Phase::Ringing if status.outgoing => Some(Tone::Waiting),
            Phase::Ringing => Some(Tone::Ringing),
            _ => None,
        });
        if let Some(people) = &status.people {
            let present: Vec<_> = people.iter().map(|it| it.tag.to_number()).collect();
            current.sound.keep(&present);
        }
    }
}

pub fn arrived(from: u64, number: u64, packet: Vec<u8>) {
    if let Some(current) = current() {
        current.sound.arrived(from, number, packet);
    }
}

/// Who is speaking now.
pub fn speaking() -> Vec<u64> {
    current().map_or_else(Vec::new, |current| current.sound.speaking())
}

pub fn mute(muted: bool) {
    if let Some(current) = current() {
        current.sound.mute(muted);
    }
}

fn record(samples: &[i16]) {
    let Some(current) = current() else { return };
    let packets = current.sound.record(samples);
    if let Some(call) = current.call() {
        for packet in packets {
            call.speak(packet);
        }
    }
}

fn play(samples: &mut [i16]) {
    match current() {
        Some(current) => current.sound.play(samples),
        None => samples.fill(0),
    }
}

/// For `call_sound.cc`.
#[cfg(not(target_os = "android"))]
mod native {
    use std::slice;

    /// # Safety
    ///
    /// `samples` must point to `count` samples, unless `count` is zero.
    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn tacita_sound_record(samples: *const i16, count: usize) {
        if count > 0 && !samples.is_null() {
            // SAFETY: the caller promises it.
            super::record(unsafe { slice::from_raw_parts(samples, count) });
        }
    }

    /// # Safety
    ///
    /// `samples` must point to `count` samples that nobody else uses meanwhile, unless
    /// `count` is zero.
    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn tacita_sound_play(samples: *mut i16, count: usize) {
        if count > 0 && !samples.is_null() {
            // SAFETY: the caller promises it.
            super::play(unsafe { slice::from_raw_parts_mut(samples, count) });
        }
    }
}

/// For `CallSound.kt`.
#[cfg(target_os = "android")]
mod native {
    use jni::JNIEnv;
    use jni::objects::{JClass, JShortArray};
    use jni::sys::jint;

    /// What the devices exchange at once is far less than this.
    const MOST: usize = tacita_voice::RATE;

    fn buffer(count: jint) -> Vec<i16> {
        vec![0; usize::try_from(count).unwrap_or_default().min(MOST)]
    }

    #[unsafe(no_mangle)]
    pub extern "system" fn Java_im_tacita_app_NativeSound_record(
        env: JNIEnv,
        _class: JClass,
        samples: JShortArray,
        count: jint,
    ) {
        let mut copy = buffer(count);
        if env.get_short_array_region(&samples, 0, &mut copy).is_ok() {
            super::record(&copy);
        }
    }

    #[unsafe(no_mangle)]
    pub extern "system" fn Java_im_tacita_app_NativeSound_play(
        env: JNIEnv,
        _class: JClass,
        samples: JShortArray,
        count: jint,
    ) {
        let mut copy = buffer(count);
        super::play(&mut copy);
        // If it fails Kotlin sees the exception, and plays silence.
        let _ = env.set_short_array_region(&samples, 0, &copy);
    }
}
