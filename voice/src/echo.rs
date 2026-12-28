//! Echo and noise. With headphones there is no echo, but nobody is made to wear them.

use sonora::config::{EchoCanceller as Echo, HighPassFilter, NoiseSuppression};
use sonora::{AudioProcessing, Config, StreamConfig};

use crate::RATE;

/// It works on 10 ms at a time.
const STEP: usize = RATE / 100;

pub struct EchoCanceller(AudioProcessing);

impl EchoCanceller {
    pub fn new() -> Self {
        let config = Config {
            echo_canceller: Some(Echo::default()),
            noise_suppression: Some(NoiseSuppression::default()),
            high_pass_filter: Some(HighPassFilter::default()),
            ..Config::default()
        };
        let stream = StreamConfig::new(RATE as u32, 1);
        let processing = AudioProcessing::builder()
            .config(config)
            .capture_config(stream)
            .render_config(stream);
        Self(processing.build())
    }

    /// Call it with everything that the speaker plays. A whole number of steps.
    pub fn played(&mut self, samples: &[f32]) {
        let mut unused = [0.0; STEP];
        for step in samples.chunks_exact(STEP) {
            // Fails only for sizes other than this.
            let _ = self.0.process_render_f32(&[step], &mut [&mut unused]);
        }
    }

    /// Cleans what the microphone has heard. A whole number of steps.
    pub fn recorded(&mut self, samples: &mut [f32]) {
        for step in samples.chunks_exact_mut(STEP) {
            let heard = step.to_vec();
            if self.0.process_capture_f32(&[&heard], &mut [step]).is_err() {
                step.copy_from_slice(&heard);
            }
        }
    }
}
