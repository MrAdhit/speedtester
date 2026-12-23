//! Measures download or upload speed to a single server until `StabilityDetector` returns a
//! stable speed, `TIME_LIMIT` elapses, or `STALL_LIMIT` elapses without transferred bytes.
//!
//! Each sample that exceeds the previous peak doubles the connection count up to
//! `MOST_CONNECTIONS` unless `TIME_LIMIT` has already elapsed. Later samples therefore run with
//! more connections than the peak unless the count is already at `MOST_CONNECTIONS`.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::Duration;

use anyhow::{Result, bail};
use tokio::task::JoinSet;
use tokio::time::{Instant, sleep, sleep_until};

use crate::connection::{
    LARGEST_UPLOAD_CHUNK_BYTES, SMALLEST_UPLOAD_CHUNK_BYTES, ServerConnection, TransferProgress,
};
use crate::stability::StabilityDetector;

const MOST_CONNECTIONS: usize = 32;

/// Each sample covers `ROUND_TRIPS_PER_SAMPLE` round trips, clamped between `SHORTEST_SAMPLE` and
/// `LONGEST_SAMPLE` to avoid noisy short samples and slow high-latency tests.
const ROUND_TRIPS_PER_SAMPLE: u32 = 10;
const SHORTEST_SAMPLE: Duration = Duration::from_millis(200);
const LONGEST_SAMPLE: Duration = Duration::from_secs(1);

/// Maximum duration of one direction's test before returning an unstable result.
const TIME_LIMIT: Duration = Duration::from_secs(15);

/// Maximum duration with no transferred bytes before returning an error.
const STALL_LIMIT: Duration = Duration::from_secs(5);

const RECONNECT_DELAY: Duration = Duration::from_millis(200);

/// Target number of confirmed upload chunks per connection in each sample, keeping per-chunk
/// accounting granular.
const UPLOAD_CHUNKS_PER_SAMPLE: usize = 32;

#[derive(Clone, Copy)]
pub enum Direction {
    Download,
    Upload,
}

#[derive(Clone, Copy)]
pub struct Measurement {
    pub bits_per_second: f64,
    /// `false` when `TIME_LIMIT` ended the test before `StabilityDetector` finished.
    pub is_stable: bool,
    /// Connection count used when the peak sample was recorded.
    pub connections_at_peak: usize,
}

/// Measures one direction's speed and passes each sample in bits per second to `on_sample`.
///
/// Samples taken before any byte has transferred are skipped. `starting_connections` must be at
/// least `1`.
pub async fn measure_speed(
    host: &str,
    latency: Duration,
    direction: Direction,
    starting_connections: usize,
    mut on_sample: impl FnMut(f64),
) -> Result<Measurement> {
    let progress = Arc::new(TransferProgress {
        bytes: AtomicU64::new(0),
        upload_chunk_bytes: AtomicUsize::new(SMALLEST_UPLOAD_CHUNK_BYTES),
    });

    // Dropping `transfers` aborts all connection tasks and closes their sockets.
    let mut transfers = JoinSet::new();
    let add_connections = |transfers: &mut JoinSet<()>, count: usize| {
        for _ in 0..count {
            transfers.spawn(connect_and_transfer(
                host.to_owned(),
                direction,
                Arc::clone(&progress),
            ));
        }
    };

    // Open the first connection directly so connection failures return an error.
    let first_connection = ServerConnection::open(host).await?;
    transfers.spawn(keep_transferring(
        first_connection,
        host.to_owned(),
        direction,
        Arc::clone(&progress),
    ));
    add_connections(&mut transfers, starting_connections - 1);
    let mut connection_count = starting_connections;
    let mut connections_at_peak = starting_connections;

    let sample_duration = sample_duration(latency);
    let mut detector = StabilityDetector::default();
    let started = Instant::now();
    let mut sample_started = started;
    let mut last_transfer_seen = started;
    let mut bytes_before_sample = 0;

    loop {
        sleep_until(sample_started + sample_duration).await;
        let now = Instant::now();
        let bytes_so_far = progress.bytes.load(Ordering::Relaxed);
        let sample_bytes = bytes_so_far - bytes_before_sample;
        let sample_seconds = (now - sample_started).as_secs_f64();
        sample_started = now;
        bytes_before_sample = bytes_so_far;

        if sample_bytes > 0 {
            last_transfer_seen = now;
        } else if now - last_transfer_seen >= STALL_LIMIT {
            bail!("the server stopped transferring data");
        }
        if bytes_so_far == 0 {
            continue;
        }

        let bits_per_second = sample_bytes as f64 * 8.0 / sample_seconds;
        on_sample(bits_per_second);

        if let Some(bits_per_second) = detector.add_sample(bits_per_second) {
            return Ok(Measurement {
                bits_per_second,
                is_stable: true,
                connections_at_peak,
            });
        }
        if detector.is_at_peak() {
            connections_at_peak = connection_count;
        }
        if now - started >= TIME_LIMIT {
            let bits_per_second = detector.average_since_peak();
            return Ok(Measurement {
                bits_per_second,
                is_stable: false,
                connections_at_peak,
            });
        }

        if detector.is_at_peak() {
            let wanted_connections = (connection_count * 2).min(MOST_CONNECTIONS);
            add_connections(&mut transfers, wanted_connections - connection_count);
            connection_count = wanted_connections;
        }
        progress.upload_chunk_bytes.store(
            upload_chunk_bytes(sample_bytes, connection_count),
            Ordering::Relaxed,
        );
    }
}

fn sample_duration(latency: Duration) -> Duration {
    (latency * ROUND_TRIPS_PER_SAMPLE).clamp(SHORTEST_SAMPLE, LONGEST_SAMPLE)
}

fn upload_chunk_bytes(bytes_per_sample: u64, connection_count: usize) -> usize {
    let chunk_bytes = bytes_per_sample as usize / (connection_count * UPLOAD_CHUNKS_PER_SAMPLE);
    chunk_bytes.clamp(SMALLEST_UPLOAD_CHUNK_BYTES, LARGEST_UPLOAD_CHUNK_BYTES)
}

/// Opens an extra connection and transfers on it, ignoring open errors so the test continues with
/// existing connections.
async fn connect_and_transfer(host: String, direction: Direction, progress: Arc<TransferProgress>) {
    if let Ok(connection) = ServerConnection::open(&host).await {
        keep_transferring(connection, host, direction, progress).await;
    }
}

async fn keep_transferring(
    mut connection: ServerConnection,
    host: String,
    direction: Direction,
    progress: Arc<TransferProgress>,
) {
    loop {
        // Ignore transfer errors and reconnect. If the server stays unreachable, `STALL_LIMIT`
        // ends the test.
        let _ = match direction {
            Direction::Download => connection.download(&progress).await,
            Direction::Upload => connection.upload(&progress).await,
        };
        connection = reconnect(&host).await;
    }
}

async fn reconnect(host: &str) -> ServerConnection {
    loop {
        sleep(RECONNECT_DELAY).await;
        if let Ok(connection) = ServerConnection::open(host).await {
            return connection;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sample_lasts_ten_round_trips_within_limits() {
        let sample_milliseconds =
            |latency| sample_duration(Duration::from_millis(latency)).as_millis();
        assert_eq!(sample_milliseconds(2), 200);
        assert_eq!(sample_milliseconds(50), 500);
        assert_eq!(sample_milliseconds(250), 1000);
    }
}
