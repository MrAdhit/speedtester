mod command;
mod connection;

use std::io::{self, ErrorKind};
use std::net::SocketAddr;
use std::time::Duration;

use anyhow::{Context, Result};
use clap::Parser;
use socket2::{Domain, Protocol, Socket, Type};
use tokio::net::TcpListener;
use tokio::time::sleep;

/// Pending connections queued by the operating system before `accept` returns them.
const ACCEPT_QUEUE_LENGTH: i32 = 1024;

/// Delay after an `accept` error such as too many open files to avoid a busy loop.
const ACCEPT_RETRY_DELAY: Duration = Duration::from_secs(1);

/// Speed test server for speedtester
#[derive(Parser)]
#[command(version)]
struct Arguments {
    /// IP address and port to accept connections on
    ///
    /// The default accepts IPv6 and IPv4 connections on every network interface.
    #[arg(short, long, value_name = "ADDRESS", default_value = "[::]:8080")]
    listen: SocketAddr,
}

#[tokio::main]
async fn main() -> Result<()> {
    let address = Arguments::parse().listen;
    let listener = listen(address).with_context(|| format!("could not listen on {address}"))?;
    println!("Listening on {}", listener.local_addr()?);

    loop {
        match listener.accept().await {
            Ok((stream, _)) => {
                // Ignore per-connection errors caused when a client disconnects or sends invalid
                // input.
                tokio::spawn(async { connection::serve(stream).await.ok() });
            }
            Err(error) if is_caused_by_client(&error) => {}
            Err(error) => {
                eprintln!("Could not accept a connection: {error}");
                sleep(ACCEPT_RETRY_DELAY).await;
            }
        }
    }
}

fn listen(address: SocketAddr) -> io::Result<TcpListener> {
    let socket = Socket::new(
        Domain::for_address(address),
        Type::STREAM,
        Some(Protocol::TCP),
    )?;
    if address.is_ipv6() {
        // Windows does not accept IPv4 connections on an IPv6 socket by default.
        socket.set_only_v6(false)?;
    }
    // Allow a restarted server to bind while previous connections stay in `TIME_WAIT`. Windows
    // allows that without `SO_REUSEADDR`, where enabling the option lets two processes share a
    // port.
    #[cfg(unix)]
    socket.set_reuse_address(true)?;
    socket.set_nonblocking(true)?;
    socket.bind(&address.into())?;
    socket.listen(ACCEPT_QUEUE_LENGTH)?;
    TcpListener::from_std(socket.into())
}

/// Returns `true` when the client closed the connection while waiting in the accept queue.
fn is_caused_by_client(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        ErrorKind::ConnectionAborted | ErrorKind::ConnectionReset
    )
}
