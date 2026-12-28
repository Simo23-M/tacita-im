//! Tones made of a few waves, so that there are no files to choose, carry or decode.

use crate::RATE;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    /// For whoever calls, while the other phone rings.
    Waiting,
    /// For whoever is called, if the system has no ringtone.
    Ringing,
}

/// A frequency in Hz, or silence, and how long it lasts in ms.
type Note = (f32, usize);

impl Tone {
    /// Repeated without end.
    fn notes(self) -> &'static [Note] {
        match self {
            // The one of Italian telephones.
            Self::Waiting => &[(425.0, 1000), (0.0, 4000)],
            Self::Ringing => &[
                (659.3, 180),
                (784.0, 180),
                (987.8, 360),
                (0.0, 280),
                (659.3, 180),
                (784.0, 180),
                (987.8, 360),
                (0.0, 1800),
            ],
        }
    }

    fn volume(self) -> f32 {
        match self {
            Self::Waiting => 0.1,
            Self::Ringing => 0.3,
        }
    }
}

/// How long a note takes to begin and to end, in samples. At once it would click.
const EDGE: usize = RATE / 100;

pub struct Playing {
    tone: Tone,
    note: usize,
    /// Samples of the note already played.
    done: usize,
}

impl Playing {
    pub fn new(tone: Tone) -> Self {
        Self {
            tone,
            note: 0,
            done: 0,
        }
    }

    pub fn fill(&mut self, samples: &mut [f32]) {
        let notes = self.tone.notes();
        for sample in samples {
            let (frequency, milliseconds) = notes[self.note];
            let length = milliseconds * RATE / 1000;
            let edge = self.done.min(length - self.done).min(EDGE) as f32 / EDGE as f32;
            let angle = self.done as f32 * frequency * std::f32::consts::TAU / RATE as f32;
            *sample = angle.sin() * edge * self.tone.volume();
            self.done += 1;
            if self.done == length {
                self.done = 0;
                self.note = (self.note + 1) % notes.len();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tones_repeat_without_clicks() {
        for tone in [Tone::Waiting, Tone::Ringing] {
            let period = tone.notes().iter().map(|note| note.1 * RATE / 1000).sum();
            let mut playing = Playing::new(tone);
            let mut once = vec![0.0; period];
            playing.fill(&mut once);
            let mut again = vec![0.0; period];
            playing.fill(&mut again);
            assert!(once == again);

            let loudest = once.iter().fold(0.0, |max: f32, s| max.max(s.abs()));
            assert!((loudest - tone.volume()).abs() < 0.01);
            let jump = |pair: &[f32]| (pair[1] - pair[0]).abs();
            let largest = once.windows(2).map(jump).fold(0.0, f32::max);
            assert!(largest < 0.05, "{largest}");
            assert!(once[0] == 0.0 && once[period - 1].abs() < 0.01);
        }
    }
}
