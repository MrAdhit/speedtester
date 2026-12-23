//! Shared result rows updated by `runner` and read by `ui` or plain-text output.

use std::fmt;
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

use crate::directory::Place;
use crate::measurement::Measurement;

pub const UNSTABLE_NOTE: &str = "* Not stable within the time limit";

#[derive(Clone, Copy, Default)]
pub enum Speed {
    #[default]
    NotMeasured,
    /// Latest sample in bits per second.
    Measuring(f64),
    Measured(Measurement),
}

impl fmt::Display for Speed {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        let (bits_per_second, mark) = match self {
            Speed::NotMeasured => return Ok(()),
            Speed::Measuring(bits_per_second) => (*bits_per_second, ""),
            Speed::Measured(measurement) if measurement.is_stable => {
                (measurement.bits_per_second, "")
            }
            Speed::Measured(measurement) => (measurement.bits_per_second, "*"),
        };

        let megabits_per_second = bits_per_second / 1e6;
        if megabits_per_second < 999.95 {
            write!(formatter, "{megabits_per_second:.1} Mbps{mark}")
        } else {
            write!(formatter, "{:.2} Gbps{mark}", megabits_per_second / 1000.0)
        }
    }
}

/// One output row for either a server or a place that failed before testing.
#[derive(Clone, Default)]
pub struct ServerResult {
    /// Server `"{city}, {country_code}"`, or the place name before server selection finishes.
    pub location: String,
    pub server: String,
    pub latency: Option<Duration>,
    pub download: Speed,
    pub upload: Speed,
    pub error: Option<String>,
}

impl ServerResult {
    pub fn latency_text(&self) -> String {
        self.latency
            .map(|latency| format!("{} ms", latency.as_millis()))
            .unwrap_or_default()
    }

    pub fn has_started(&self) -> bool {
        !matches!(self.download, Speed::NotMeasured)
    }

    pub fn is_unstable(&self) -> bool {
        [self.download, self.upload]
            .iter()
            .any(|speed| matches!(speed, Speed::Measured(measurement) if !measurement.is_stable))
    }
}

pub struct Results {
    rows: Mutex<Vec<ServerResult>>,
}

impl Results {
    pub fn new(places: &[Place]) -> Self {
        let waiting = |place: &Place| ServerResult {
            location: place.to_string(),
            ..ServerResult::default()
        };
        Self {
            rows: Mutex::new(places.iter().map(waiting).collect()),
        }
    }

    pub fn lock(&self) -> MutexGuard<'_, Vec<ServerResult>> {
        self.rows
            .lock()
            .expect("no test should panic while it updates the results")
    }

    pub fn replace_all(&self, rows: Vec<ServerResult>) {
        *self.lock() = rows;
    }

    pub fn update(&self, row: usize, change: impl FnOnce(&mut ServerResult)) {
        change(&mut self.lock()[row]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn speeds_are_shown_in_a_readable_unit() {
        let speed = |bits_per_second, is_stable| {
            let measurement = Measurement {
                bits_per_second,
                is_stable,
                connections_at_peak: 1,
            };
            Speed::Measured(measurement).to_string()
        };
        assert_eq!(speed(48_240_000.0, true), "48.2 Mbps");
        assert_eq!(speed(999_960_000.0, true), "1.00 Gbps");
        assert_eq!(speed(48_240_000.0, false), "48.2 Mbps*");
        assert_eq!(Speed::NotMeasured.to_string(), "");
    }
}
