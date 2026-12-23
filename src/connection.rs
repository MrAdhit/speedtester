//! Client for the line-based TCP protocol used by Ookla speed test servers.
//!
//! Commands sent by this module:
//!
//! - `PING <number>\n`: expects a response line starting with `PONG`.
//! - `DOWNLOAD <bytes>\n`: reads raw response bytes until the connection closes.
//! - `UPLOAD <bytes> 0\n`: followed by payload bytes and a trailing `\n` so the command line and
//!   body total `<bytes>`. Each response line starts with `OK <confirmed_bytes>`.

use std::sync::LazyLock;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;
use tokio::net::tcp::{OwnedReadHalf, OwnedWriteHalf};
use tokio::time::timeout;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const RECEIVE_BUFFER_BYTES: usize = 256 * 1024;

/// Large enough that the server keeps sending until the caller closes the connection.
const DOWNLOAD_REQUEST_BYTES: u64 = 100_000_000_000;

pub const SMALLEST_UPLOAD_CHUNK_BYTES: usize = 4 * 1024;
pub const LARGEST_UPLOAD_CHUNK_BYTES: usize = 1024 * 1024;

/// Random ASCII alphanumeric bytes so proxies or links cannot compress the upload payload.
static UPLOAD_CONTENT: LazyLock<Vec<u8>> = LazyLock::new(|| {
    (0..LARGEST_UPLOAD_CHUNK_BYTES)
        .map(|_| fastrand::alphanumeric() as u8)
        .collect()
});

/// Shared byte counter and upload chunk size updated across all connections in one test.
pub struct TransferProgress {
    pub bytes: AtomicU64,
    pub upload_chunk_bytes: AtomicUsize,
}

pub struct ServerConnection {
    stream: TcpStream,
}

impl ServerConnection {
    pub async fn open(host: &str) -> Result<Self> {
        let stream = timeout(CONNECT_TIMEOUT, TcpStream::connect(host))
            .await
            .context("the server did not answer")?
            .context("could not connect to the server")?;
        stream.set_nodelay(true)?;
        Ok(Self { stream })
    }

    /// Sends `ping_count` sequential pings and returns the median round-trip time (upper middle
    /// when `ping_count` is even).
    pub async fn measure_latency(self, ping_count: usize) -> Result<Duration> {
        let mut stream = BufReader::new(self.stream);
        let mut round_trips = Vec::with_capacity(ping_count);
        let mut answer = String::new();

        for number in 0..ping_count {
            let sent_at = Instant::now();
            stream
                .write_all(format!("PING {number}\n").as_bytes())
                .await?;
            answer.clear();
            stream.read_line(&mut answer).await?;
            if !answer.starts_with("PONG") {
                bail!("the server did not answer a ping");
            }
            round_trips.push(sent_at.elapsed());
        }

        round_trips.sort();
        Ok(round_trips[ping_count / 2])
    }

    /// Streams download bytes into `progress.bytes` until the connection closes or fails.
    pub async fn download(mut self, progress: &TransferProgress) -> Result<()> {
        let request = format!("DOWNLOAD {DOWNLOAD_REQUEST_BYTES}\n");
        self.stream.write_all(request.as_bytes()).await?;

        let mut buffer = vec![0; RECEIVE_BUFFER_BYTES];
        loop {
            let received = self.stream.read(&mut buffer).await?;
            if received == 0 {
                bail!("the server ended the download");
            }
            progress.bytes.fetch_add(received as u64, Ordering::Relaxed);
        }
    }

    /// Uploads chunks until the connection closes or fails, counting only bytes confirmed by `OK`
    /// lines from the server.
    ///
    /// Counting bytes written to the socket would include data still queued in the OS send buffer.
    pub async fn upload(self, progress: &TransferProgress) -> Result<()> {
        let (receiver, sender) = self.stream.into_split();
        tokio::try_join!(
            send_chunks(sender, progress),
            count_confirmations(receiver, progress)
        )?;
        Ok(())
    }
}

async fn send_chunks(mut sender: OwnedWriteHalf, progress: &TransferProgress) -> Result<()> {
    let mut chunk = Vec::new();
    loop {
        let chunk_bytes = progress.upload_chunk_bytes.load(Ordering::Relaxed);
        if chunk.len() != chunk_bytes {
            chunk = build_upload_chunk(chunk_bytes);
        }
        sender.write_all(&chunk).await?;
    }
}

fn build_upload_chunk(chunk_bytes: usize) -> Vec<u8> {
    let mut chunk = format!("UPLOAD {chunk_bytes} 0\n").into_bytes();
    let content_bytes = chunk_bytes - chunk.len() - 1;
    chunk.extend_from_slice(&UPLOAD_CONTENT[..content_bytes]);
    chunk.push(b'\n');
    chunk
}

async fn count_confirmations(receiver: OwnedReadHalf, progress: &TransferProgress) -> Result<()> {
    let mut lines = BufReader::new(receiver).lines();
    while let Some(line) = lines.next_line().await? {
        let confirmed_bytes: u64 = line
            .strip_prefix("OK ")
            .and_then(|confirmation| confirmation.split(' ').next())
            .and_then(|bytes| bytes.parse().ok())
            .with_context(|| format!("unexpected answer to an upload: {line}"))?;
        progress.bytes.fetch_add(confirmed_bytes, Ordering::Relaxed);
    }
    bail!("the server ended the upload")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_upload_chunk_has_exactly_the_announced_size() {
        for chunk_bytes in [
            SMALLEST_UPLOAD_CHUNK_BYTES,
            99_999,
            LARGEST_UPLOAD_CHUNK_BYTES,
        ] {
            let chunk = build_upload_chunk(chunk_bytes);
            assert_eq!(chunk.len(), chunk_bytes);
            assert!(chunk.starts_with(format!("UPLOAD {chunk_bytes} 0\n").as_bytes()));
            assert!(chunk.ends_with(b"\n"));
        }
    }
}
