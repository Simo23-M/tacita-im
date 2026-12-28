//! The sound of a call: from the microphone to packets, and from packets to the speaker.
//! See ADR 0028.
//!
//! It opens no device and sends nothing. Whoever has the devices calls [`Sound::record`]
//! and [`Sound::play`], and whoever has the network [`Sound::arrived`].
//!
//! | Module | Responsibility |
//! |---|---|
//! | [`waiting`] | Making up for a network that delivers in bursts |
//! | [`echo`] | Removing what the speaker plays from what the microphone hears |
//! | [`tone`] | What is heard while nobody has answered |

mod echo;
mod tone;
mod waiting;

use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::sync::{Mutex, MutexGuard, PoisonError};

use opusic_c::{Application, Bitrate, Channels, Decoder, Encoder, SampleRate};

use echo::EchoCanceller;
use tone::Playing;
pub use tone::Tone;
use waiting::{Next, Waiting};

/// Samples in a second, with one channel.
pub const RATE: usize = 48_000;
/// Samples in a packet: 20 ms.
pub const FRAME: usize = RATE / 50;
/// Bytes in a packet, whatever is being said. If silence took less, the relay would see
/// who is talking.
pub const PACKET: usize = 80;

#[derive(Debug, thiserror::Error)]
#[error("cannot prepare the sound: {0}")]
pub struct Error(&'static str);

/// The sound of one call. The devices and the network may use it from different threads.
pub struct Sound {
    microphone: Mutex<Microphone>,
    speaker: Mutex<Speaker>,
    /// Missing if the system does it.
    echo: Option<Mutex<EchoCanceller>>,
}

struct Microphone {
    encoder: Encoder,
    /// Less than a packet.
    samples: Vec<f32>,
    muted: bool,
}

struct Speaker {
    /// Everyone else in the call who has spoken.
    voices: HashMap<u64, Voice>,
    tone: Option<Playing>,
    /// Decoded and not played yet: less than a packet.
    samples: Vec<f32>,
}

/// What comes from one person.
struct Voice {
    decoder: Decoder,
    waiting: Waiting,
    /// For how many packets more they count as speaking.
    speaking: u32,
}

/// How loud someone speaks at least, on average, from 0 to 1.
const AUDIBLE: f32 = 0.01;
/// A pause this long, in packets, is still part of what someone is saying: 300 ms.
const PAUSE: u32 = 15;

impl Sound {
    /// `cancel_echo` if neither the system nor the devices do it.
    pub fn new(cancel_echo: bool) -> Result<Self, Error> {
        let rate = SampleRate::Hz48000;
        let mut encoder = Encoder::new(Channels::Mono, rate, Application::Voip)
            .map_err(|error| Error(error.message()))?;
        let bits = u32::try_from(PACKET * 8 * RATE / FRAME).expect("a small constant");
        encoder
            .set_bitrate(Bitrate::Value(bits))
            .and_then(|()| encoder.set_vbr(false))
            .map_err(|error| Error(error.message()))?;
        Ok(Self {
            microphone: Mutex::new(Microphone {
                encoder,
                samples: Vec::with_capacity(FRAME),
                muted: false,
            }),
            speaker: Mutex::new(Speaker {
                voices: HashMap::new(),
                tone: None,
                samples: Vec::with_capacity(FRAME),
            }),
            echo: cancel_echo.then(|| Mutex::new(EchoCanceller::new())),
        })
    }

    /// Takes what the microphone has heard, and returns the packets that are ready.
    pub fn record(&self, samples: &[i16]) -> Vec<Vec<u8>> {
        let mut microphone = lock(&self.microphone);
        let mut packets = Vec::new();
        for &sample in samples {
            microphone.samples.push(f32::from(sample) / 32768.0);
            if microphone.samples.len() == FRAME {
                if let Some(echo) = &self.echo {
                    lock(echo).recorded(&mut microphone.samples);
                }
                packets.extend(microphone.encode());
            }
        }
        packets
    }

    /// Others hear silence, and the relay sees no difference.
    pub fn mute(&self, muted: bool) {
        lock(&self.microphone).muted = muted;
    }

    /// Takes a packet of someone. The numbers of each grow, and tell which are missing.
    pub fn arrived(&self, from: u64, number: u64, packet: Vec<u8>) {
        let mut speaker = lock(&self.speaker);
        let voice = match speaker.voices.entry(from) {
            Entry::Occupied(voice) => voice.into_mut(),
            Entry::Vacant(place) => {
                // It fails only without memory, and the next packet tries again.
                let Ok(decoder) = Decoder::new(Channels::Mono, SampleRate::Hz48000) else {
                    return;
                };
                place.insert(Voice {
                    decoder,
                    waiting: Waiting::default(),
                    speaking: 0,
                })
            }
        };
        voice.waiting.arrived(number, packet);
    }

    /// Forgets those who are no longer in the call.
    pub fn keep(&self, present: &[u64]) {
        lock(&self.speaker)
            .voices
            .retain(|from, _| present.contains(from));
    }

    /// Who is speaking now.
    pub fn speaking(&self) -> Vec<u64> {
        let speaker = lock(&self.speaker);
        let voices = speaker.voices.iter();
        voices
            .filter(|(_, voice)| voice.speaking > 0)
            .map(|(from, _)| *from)
            .collect()
    }

    /// Plays a tone in place of the voice, or stops it.
    pub fn set_tone(&self, tone: Option<Tone>) {
        lock(&self.speaker).tone = tone.map(Playing::new);
    }

    /// Fills `samples` with what the speaker must play now. Never waits.
    pub fn play(&self, samples: &mut [i16]) {
        let mut speaker = lock(&self.speaker);
        for sample in samples {
            if speaker.samples.is_empty() {
                speaker.samples = speaker.next();
                if let Some(echo) = &self.echo {
                    lock(echo).played(&speaker.samples);
                }
                // The first is taken from the end.
                speaker.samples.reverse();
            }
            let next = speaker.samples.pop().unwrap_or_default();
            *sample = (next.clamp(-1.0, 1.0) * 32767.0) as i16;
        }
    }
}

impl Microphone {
    fn encode(&mut self) -> Option<Vec<u8>> {
        if self.muted {
            self.samples.fill(0.0);
        }
        let mut packet = vec![0; PACKET];
        let length = self
            .encoder
            .encode_float_to_slice(&self.samples, &mut packet);
        self.samples.clear();
        // Cannot fail with these sizes. If it did, the other side would hear a gap.
        (length == Ok(PACKET)).then_some(packet)
    }
}

impl Speaker {
    /// The next packet of everyone, decoded and mixed.
    fn next(&mut self) -> Vec<f32> {
        let mut mixed = vec![0.0; FRAME];
        if let Some(tone) = &mut self.tone {
            tone.fill(&mut mixed);
            return mixed;
        }
        for voice in self.voices.values_mut() {
            if let Some(samples) = voice.next() {
                for (sum, sample) in mixed.iter_mut().zip(samples) {
                    *sum += sample;
                }
            }
        }
        mixed
    }
}

impl Voice {
    fn next(&mut self) -> Option<Vec<f32>> {
        self.speaking = self.speaking.saturating_sub(1);
        let packet = match self.waiting.next() {
            Next::Packet(packet) => packet,
            // Decoding nothing continues the last sound, more and more quietly.
            Next::Missing => Vec::new(),
            Next::Silence => return None,
        };
        let mut samples = vec![0.0; FRAME];
        let decoded = self
            .decoder
            .decode_float_to_slice(&packet, &mut samples, false);
        if decoded != Ok(FRAME) {
            // Not a packet of this program. The rest of the call may still be good.
            return None;
        }
        let sum: f32 = samples.iter().map(|sample| sample * sample).sum();
        if (sum / FRAME as f32).sqrt() >= AUDIBLE {
            self.speaking = PAUSE;
        }
        Some(samples)
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wave(frequency: f32, samples: usize) -> Vec<i16> {
        let angle = |n: usize| n as f32 * frequency * std::f32::consts::TAU / RATE as f32;
        (0..samples)
            .map(|n| (angle(n).sin() * 10_000.0) as i16)
            .collect()
    }

    fn loudness(samples: &[i16]) -> f64 {
        let sum: f64 = samples.iter().map(|&s| f64::from(s).powi(2)).sum();
        (sum / samples.len() as f64).sqrt()
    }

    /// How much of `samples` is a wave of this frequency, from 0 to 1.
    fn share(samples: &[i16], frequency: f64) -> f64 {
        let (mut a, mut b, mut all) = (0.0, 0.0, 0.0);
        for (n, &sample) in samples.iter().enumerate() {
            let angle = n as f64 * frequency * std::f64::consts::TAU / RATE as f64;
            let sample = f64::from(sample);
            a += sample * angle.cos();
            b += sample * angle.sin();
            all += sample * sample;
        }
        2.0 * (a * a + b * b) / (all * samples.len() as f64)
    }

    /// Passes everything on, and returns what the other side hears.
    fn talk(from: &Sound, to: &Sound, voice: &[i16]) -> Vec<i16> {
        let mut heard = Vec::new();
        // Devices do not use the size of our packets.
        for (number, piece) in voice.chunks(441).enumerate() {
            for (n, packet) in from.record(piece).into_iter().enumerate() {
                to.arrived(0, (number * 10 + n) as u64, packet);
            }
            let mut samples = vec![0; piece.len()];
            to.play(&mut samples);
            heard.extend(samples);
        }
        heard
    }

    #[test]
    fn a_voice_arrives() {
        let (alice, bob) = (Sound::new(false).unwrap(), Sound::new(false).unwrap());
        let heard = talk(&alice, &bob, &wave(440.0, RATE));
        let end = &heard[RATE / 2..];
        assert!(share(end, 440.0) > 0.95, "{}", share(end, 440.0));
        let ratio = loudness(end) / loudness(&wave(440.0, RATE));
        assert!((0.8..1.2).contains(&ratio), "{ratio}");
    }

    #[test]
    fn packets_say_nothing_about_the_sound() {
        let sound = Sound::new(false).unwrap();
        let noise: Vec<i16> = (0..RATE as u32)
            .map(|n| (n.wrapping_mul(2_654_435_761) >> 17) as i16)
            .collect();
        for samples in [wave(300.0, RATE), vec![0; RATE], noise] {
            let packets = sound.record(&samples);
            assert_eq!(packets.len(), 50);
            assert!(packets.iter().all(|packet| packet.len() == PACKET));
        }
        sound.mute(true);
        let packets = sound.record(&wave(300.0, RATE));
        assert!(packets.len() == 50 && packets.iter().all(|packet| packet.len() == PACKET));
    }

    #[test]
    fn a_muted_microphone_sends_silence() {
        let (alice, bob) = (Sound::new(false).unwrap(), Sound::new(false).unwrap());
        alice.mute(true);
        let heard = talk(&alice, &bob, &wave(440.0, RATE));
        assert!(loudness(&heard) < 2.0, "{}", loudness(&heard));
        alice.mute(false);
        let heard = talk(&alice, &bob, &wave(440.0, RATE));
        assert!(loudness(&heard[RATE / 2..]) > 5_000.0);
    }

    #[test]
    fn nonsense_from_the_other_side_is_silence() {
        let sound = Sound::new(false).unwrap();
        for number in 0..200_u64 {
            let bytes = (0..number).map(|n| (n * number * 37 % 251) as u8);
            sound.arrived(0, number, bytes.collect());
            let mut samples = [0; FRAME];
            sound.play(&mut samples);
        }
        // What follows is heard.
        let other = Sound::new(false).unwrap();
        for (n, packet) in other.record(&wave(440.0, RATE)).into_iter().enumerate() {
            sound.arrived(0, 1000 + n as u64, packet);
            sound.play(&mut [0; FRAME]);
        }
        let mut samples = [0; FRAME];
        sound.play(&mut samples);
        assert!(loudness(&samples) > 5_000.0);
    }

    #[test]
    fn a_tone_takes_the_place_of_the_voice() {
        let sound = Sound::new(false).unwrap();
        let mut samples = vec![0; RATE];
        sound.play(&mut samples);
        assert_eq!(loudness(&samples), 0.0);
        sound.set_tone(Some(Tone::Waiting));
        sound.play(&mut samples);
        assert!(share(&samples, 425.0) > 0.95);
        sound.set_tone(None);
        sound.play(&mut samples);
        assert_eq!(loudness(&samples), 0.0);
    }

    #[test]
    fn the_echo_of_the_speaker_does_not_go_back() {
        // Bursts, like syllables.
        let voice: Vec<i16> = (0..RATE as u32 * 8)
            .map(|n| {
                let noise = f64::from(n.wrapping_mul(2_654_435_761) >> 16) / 65536.0 - 0.5;
                let burst = (f64::from(n) / 4_800.0).sin().max(0.0);
                (noise * burst * 16_000.0) as i16
            })
            .collect();
        let echo_of = |cancel| {
            let (far, near) = (Sound::new(false).unwrap(), Sound::new(cancel).unwrap());
            let mut air = vec![0; RATE * 80 / 1000];
            let mut back = Vec::new();
            for (number, piece) in voice.chunks(FRAME).enumerate() {
                for packet in far.record(piece) {
                    near.arrived(0, number as u64, packet);
                }
                let mut played = [0; FRAME];
                near.play(&mut played);
                air.extend(played.map(|sample| sample / 3));
                let heard: Vec<i16> = air.drain(..FRAME).collect();
                for packet in near.record(&heard) {
                    far.arrived(0, number as u64, packet);
                }
                far.play(&mut played);
                back.extend(played);
            }
            loudness(&back[RATE * 5..])
        };
        let (with, without) = (echo_of(true), echo_of(false));
        assert!(without > 300.0, "{without}");
        assert!(with < without / 10.0, "{with} {without}");
    }

    #[test]
    fn who_speaks_near_the_microphone_is_still_heard() {
        let (alice, bob) = (Sound::new(true).unwrap(), Sound::new(false).unwrap());
        // A vowel: a deep note with many others above it.
        let vowel: Vec<i16> = (0..RATE * 3)
            .map(|n| {
                let part = |k: usize| {
                    let angle = (n * k * 150) as f64 * std::f64::consts::TAU / RATE as f64;
                    angle.sin() / k as f64
                };
                // It stops now and then, or it would be a noise.
                let on = n % (RATE / 2) < RATE / 3;
                let sum: f64 = (1..12).map(part).sum();
                (f64::from(u8::from(on)) * sum * 5_000.0) as i16
            })
            .collect();
        let heard = talk(&alice, &bob, &vowel);
        let ratio = loudness(&heard[RATE..]) / loudness(&vowel[RATE..]);
        assert!((0.4..1.5).contains(&ratio), "{ratio}");
    }

    #[test]
    fn everyone_is_heard_together() {
        let people = [440.0, 1000.0].map(|frequency| (Sound::new(false).unwrap(), frequency));
        let listener = Sound::new(false).unwrap();
        let mut heard = Vec::new();
        for number in 0..50 {
            for (from, (person, frequency)) in people.iter().enumerate() {
                let voice = wave(*frequency, RATE);
                let piece = &voice[number * FRAME..][..FRAME];
                for packet in person.record(piece) {
                    listener.arrived(from as u64, number as u64, packet);
                }
            }
            let mut samples = vec![0; FRAME];
            listener.play(&mut samples);
            heard.extend(samples);
        }
        let end = &heard[RATE / 2..];
        for (_, frequency) in &people {
            let share = share(end, f64::from(*frequency));
            assert!((0.4..0.6).contains(&share), "{share}");
        }
        let speaking = || {
            let mut speaking = listener.speaking();
            speaking.sort();
            speaking
        };
        assert_eq!(speaking(), [0, 1]);
        listener.keep(&[1]);
        assert_eq!(speaking(), [1]);
        // One who only makes silence.
        let silent = Sound::new(false).unwrap();
        for number in 0..5 {
            for packet in silent.record(&[0; FRAME]) {
                listener.arrived(2, number, packet);
            }
        }
        listener.play(&mut [0; 5 * FRAME]);
        assert_eq!(speaking(), [1]);
        listener.play(&mut [0; 30 * FRAME]);
        assert_eq!(speaking(), [0; 0]);
    }
}
