//! Turning the Electron's 1-bit speaker into audio samples.
//!
//! The speaker is a single bit that the ULA flips at up to 16 MHz. We are
//! told, once per tick (2 MHz), for how much of the tick it was high, and
//! average that over each output sample period. Averaging is a simple
//! low-pass filter, which stops fast toggling from aliasing into audible noise.

/// Never keep more than this many unread samples, even if nobody listens.
const MAX_BUFFERED_SAMPLES: usize = 1 << 16;

#[derive(Clone, Debug)]
pub struct Sampler {
    /// Off by default so that headless runs and tests pay nothing.
    pub enabled: bool,
    ticks_per_sample: f64,
    /// How much of the current sample period has passed, in ticks (a
    /// fraction, because a sample is rarely a whole number of ticks).
    elapsed: f64,
    /// Ticks' worth of "high" in that time.
    high: f64,
    samples: Vec<f32>,
}

impl Sampler {
    /// `clock_hz` is the tick rate, `sample_rate` the audio device's.
    pub fn new(clock_hz: f64, sample_rate: f64) -> Self {
        Sampler {
            enabled: false,
            ticks_per_sample: clock_hz / sample_rate,
            elapsed: 0.0,
            high: 0.0,
            samples: Vec::new(),
        }
    }

    pub fn set_sample_rate(&mut self, clock_hz: f64, sample_rate: f64) {
        self.ticks_per_sample = clock_hz / sample_rate;
    }

    /// Call once per tick with the fraction of it the speaker was high (0 to
    /// 1). Returns true when this tick completed an output sample.
    ///
    /// Each output sample is the exact average of the speaker level over its
    /// period. A period is rarely a whole number of ticks (2 MHz / 44.1 kHz
    /// is 45.35), so the tick that crosses a boundary is split between the
    /// two samples it touches. Getting this wrong makes a speaker that is
    /// perfectly still sound like a faint tone.
    pub fn tick(&mut self, level: f32) -> bool {
        if !self.enabled {
            return false;
        }
        let level = level as f64;
        let time_left = self.ticks_per_sample - self.elapsed;
        if time_left > 1.0 {
            self.elapsed += 1.0;
            self.high += level;
            return false;
        }
        // This tick finishes the sample: the first `time_left` of it belongs
        // to this sample, the rest to the next.
        self.high += level * time_left;
        self.samples
            .push((self.high / self.ticks_per_sample) as f32);
        let carried = 1.0 - time_left;
        self.elapsed = carried;
        self.high = level * carried;
        if self.samples.len() > MAX_BUFFERED_SAMPLES {
            self.samples.drain(..MAX_BUFFERED_SAMPLES / 2);
        }
        true
    }

    /// Hand over the samples produced since the last call.
    pub fn take_samples(&mut self) -> Vec<f32> {
        std::mem::take(&mut self.samples)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn produces_one_sample_per_period() {
        let mut sampler = Sampler::new(1_000_000.0, 1000.0); // 1000 ticks per sample
        sampler.enabled = true;
        for _ in 0..5000 {
            sampler.tick(0.0);
        }
        assert_eq!(sampler.take_samples().len(), 5);
        assert!(sampler.take_samples().is_empty());
    }

    #[test]
    fn disabled_means_nothing_is_kept() {
        let mut sampler = Sampler::new(1_000_000.0, 1000.0);
        for _ in 0..5000 {
            assert!(!sampler.tick(1.0));
        }
        assert!(sampler.take_samples().is_empty());
    }

    #[test]
    fn a_steady_level_gives_that_level_exactly_even_with_fractional_periods() {
        // 2 MHz / 44.1 kHz is not a whole number of ticks: a still speaker
        // must still give a flat line.
        for level in [0.0, 0.25, 1.0] {
            let mut sampler = Sampler::new(2_000_000.0, 44_100.0);
            sampler.enabled = true;
            for _ in 0..200_000 {
                sampler.tick(level);
            }
            let samples = sampler.take_samples();
            assert!(samples.len() > 4000);
            assert!(
                samples.iter().all(|&s| (s - level).abs() < 1e-5),
                "level {level}"
            );
        }
    }

    #[test]
    fn a_square_wave_averages_to_half() {
        let mut sampler = Sampler::new(1_000_000.0, 1000.0);
        sampler.enabled = true;
        for i in 0..100_000u32 {
            sampler.tick(if i % 2 == 0 { 1.0 } else { 0.0 });
        }
        let samples = sampler.take_samples();
        assert!(samples.iter().all(|&s| (s - 0.5).abs() < 1e-3));
    }

    #[test]
    fn the_buffer_is_capped_when_nobody_reads() {
        let mut sampler = Sampler::new(1_000.0, 1_000.0); // one sample per tick
        sampler.enabled = true;
        for _ in 0..(MAX_BUFFERED_SAMPLES * 2) {
            sampler.tick(0.5);
        }
        assert!(sampler.take_samples().len() <= MAX_BUFFERED_SAMPLES);
    }

    #[test]
    fn the_rate_can_change() {
        let mut sampler = Sampler::new(1_000_000.0, 1000.0);
        sampler.enabled = true;
        sampler.set_sample_rate(1_000_000.0, 2000.0);
        for _ in 0..1000 {
            sampler.tick(0.0);
        }
        assert_eq!(sampler.take_samples().len(), 2);
    }
}
