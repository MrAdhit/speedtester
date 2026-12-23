//! Detects when a sequence of speed samples has stabilized.
//!
//! Any sample strictly above `peak` becomes the new `peak` and clears `samples_since_peak`. Once
//! `SAMPLES_UNDER_PEAK_WHEN_STABLE` consecutive samples stay at or below `peak`, the detector
//! returns the mean of `peak` and those samples.

const SAMPLES_UNDER_PEAK_WHEN_STABLE: usize = 3;

#[derive(Default)]
pub struct StabilityDetector {
    peak: f64,
    samples_since_peak: Vec<f64>,
}

impl StabilityDetector {
    /// Records `speed` and returns the final mean once stabilization completes.
    pub fn add_sample(&mut self, speed: f64) -> Option<f64> {
        if speed > self.peak {
            self.peak = speed;
            self.samples_since_peak.clear();
            return None;
        }

        self.samples_since_peak.push(speed);
        let is_stable = self.samples_since_peak.len() == SAMPLES_UNDER_PEAK_WHEN_STABLE;
        is_stable.then(|| self.average_since_peak())
    }

    /// Returns whether no samples have been recorded since the current `peak`.
    pub fn is_at_peak(&self) -> bool {
        self.samples_since_peak.is_empty()
    }

    /// Returns the mean of `peak` and all samples recorded after `peak`.
    pub fn average_since_peak(&self) -> f64 {
        let sum = self.peak + self.samples_since_peak.iter().sum::<f64>();
        sum / (1 + self.samples_since_peak.len()) as f64
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Feeds `samples` into a detector and returns `(sample_count, result)` if it stabilizes.
    fn run(samples: &[f64]) -> Option<(usize, f64)> {
        let mut detector = StabilityDetector::default();
        samples
            .iter()
            .enumerate()
            .find_map(|(index, &speed)| Some((index + 1, detector.add_sample(speed)?)))
    }

    #[test]
    fn stops_after_three_samples_under_the_peak() {
        let samples = [
            10.0, 50.0, 150.0, 200.0, 210.0, 300.0, 310.0, 300.0, 305.0, 301.0,
        ];
        assert_eq!(run(&samples), Some((10, 304.0)));
    }

    #[test]
    fn a_new_peak_restarts_the_count() {
        let samples = [100.0, 90.0, 95.0, 120.0, 110.0, 115.0];
        assert_eq!(run(&samples), None);
    }

    #[test]
    fn a_perfectly_flat_speed_is_stable() {
        assert_eq!(run(&[100.0; 10]), Some((4, 100.0)));
    }

    #[test]
    fn a_short_burst_counts_towards_the_result() {
        assert_eq!(run(&[310.0, 100.0, 100.0, 100.0]), Some((4, 152.5)));
    }
}
