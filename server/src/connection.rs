//! Serves commands sequentially on one client connection until the client closes the connection
//! or triggers an error.

use std::sync::LazyLock;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use tokio::io::{
    AsyncBufRead, AsyncBufReadExt, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader,
};
use tokio::net::TcpStream;
use tokio::time::timeout;

use crate::command::Command;

/// Time without bytes transferred on a read or write before closing the connection, so clients that
/// disappear without closing their connections do not hold resources. Longer than `speedtester`'s
/// `15 s` measurement limit and `5 s` stall limit so active tests stay open.
const IDLE_LIMIT: Duration = Duration::from_secs(30);

/// Limits buffered line length from clients that never send `\n`.
const LONGEST_COMMAND_BYTES: u64 = 64;

const RECEIVE_BUFFER_BYTES: usize = 256 * 1024;
const DOWNLOAD_CONTENT_BYTES: usize = 1024 * 1024;

/// Random bytes so links or proxies cannot compress downloads. Each download repeats this buffer.
static DOWNLOAD_CONTENT: LazyLock<Vec<u8>> = LazyLock::new(|| {
    let mut content = vec![0; DOWNLOAD_CONTENT_BYTES];
    fastrand::fill(&mut content);
    content
});

pub async fn serve(stream: TcpStream) -> Result<()> {
    // Send `PONG` and `OK` lines immediately because clients time them.
    stream.set_nodelay(true)?;
    let mut stream = BufReader::with_capacity(RECEIVE_BUFFER_BYTES, stream);

    while let Some(command) = receive_command(&mut stream).await? {
        match command {
            Command::Ping => send(&mut stream, b"PONG\n").await?,
            Command::Download { bytes } => send_content(&mut stream, bytes).await?,
            Command::Upload {
                bytes,
                content_bytes,
            } => {
                discard_content(&mut stream, content_bytes).await?;
                send(&mut stream, format!("OK {bytes}\n").as_bytes()).await?;
            }
        }
    }
    Ok(())
}

/// Returns `Ok(None)` when the client closes the connection before the next command.
async fn receive_command(stream: &mut (impl AsyncBufRead + Unpin)) -> Result<Option<Command>> {
    let mut line = String::new();
    let mut limited_stream = stream.take(LONGEST_COMMAND_BYTES);
    timeout(IDLE_LIMIT, limited_stream.read_line(&mut line)).await??;

    if line.is_empty() {
        return Ok(None);
    }
    if !line.ends_with('\n') {
        bail!("the command is incomplete or too long");
    }
    Command::parse(&line)
        .context("the command is invalid")
        .map(Some)
}

async fn send_content(stream: &mut (impl AsyncWrite + Unpin), bytes: u64) -> Result<()> {
    let mut unsent_bytes = bytes;
    let mut position = 0;
    while unsent_bytes > 0 {
        let content = &DOWNLOAD_CONTENT[position..];
        let content = &content[..limit_to(content.len(), unsent_bytes)];
        let sent = send_some(stream, content).await?;
        unsent_bytes -= sent as u64;
        position = (position + sent) % DOWNLOAD_CONTENT_BYTES;
    }
    Ok(())
}

async fn discard_content(stream: &mut (impl AsyncBufRead + Unpin), bytes: u64) -> Result<()> {
    let mut missing_bytes = bytes;
    while missing_bytes > 0 {
        let received = timeout(IDLE_LIMIT, stream.fill_buf()).await??.len();
        if received == 0 {
            bail!("the client closed the connection during an upload");
        }
        let discarded = limit_to(received, missing_bytes);
        stream.consume(discarded);
        missing_bytes -= discarded as u64;
    }
    Ok(())
}

async fn send(stream: &mut (impl AsyncWrite + Unpin), mut bytes: &[u8]) -> Result<()> {
    while !bytes.is_empty() {
        let sent = send_some(stream, bytes).await?;
        bytes = &bytes[sent..];
    }
    Ok(())
}

async fn send_some(stream: &mut (impl AsyncWrite + Unpin), bytes: &[u8]) -> Result<usize> {
    let sent = timeout(IDLE_LIMIT, stream.write(bytes)).await??;
    if sent == 0 {
        bail!("the connection does not accept more data");
    }
    Ok(sent)
}

fn limit_to(length: usize, limit: u64) -> usize {
    limit.min(length as u64) as usize
}

#[cfg(test)]
mod tests {
    use tokio::net::TcpListener;

    use super::*;

    /// Sends `request`, shuts down the write half, and returns all bytes received from `serve`.
    async fn answer_to(request: &[u8]) -> Vec<u8> {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mut client = TcpStream::connect(listener.local_addr().unwrap())
            .await
            .unwrap();
        let (server_side, _) = listener.accept().await.unwrap();
        tokio::spawn(serve(server_side));

        client.write_all(request).await.unwrap();
        client.shutdown().await.unwrap();
        let mut answer = Vec::new();
        client.read_to_end(&mut answer).await.unwrap();
        answer
    }

    #[tokio::test]
    async fn commands_on_one_connection_are_answered_in_order() {
        let answer = answer_to(b"PING 0\nDOWNLOAD 3000000\nUPLOAD 20 0\n1234567\nPING 1\n").await;
        assert_eq!(answer.len(), 5 + 3_000_000 + 6 + 5);
        assert!(answer.starts_with(b"PONG\n"));
        assert!(answer.ends_with(b"OK 20\nPONG\n"));
    }

    #[tokio::test]
    async fn an_incomplete_upload_is_not_confirmed() {
        assert_eq!(answer_to(b"UPLOAD 4096 0\n1234567\n").await, b"");
    }

    #[tokio::test]
    async fn an_invalid_command_closes_the_connection() {
        assert_eq!(answer_to(b"HELLO\n").await, b"");
    }

    #[tokio::test]
    async fn a_too_long_command_is_rejected() {
        let line = format!("PING {}\n", "1".repeat(LONGEST_COMMAND_BYTES as usize));
        assert!(receive_command(&mut line.as_bytes()).await.is_err());
    }
}
