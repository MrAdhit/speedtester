# speedtester-server

`speedtester-server` is a TCP speed test server for [`speedtester`](../README.md). The server uses
no configuration file and writes nothing to disk.

## Run without installing

The scripts below download the latest release binary into a temporary directory, run the binary with
any arguments passed to the script, and delete the binary when the server stops. Press `Ctrl+C` to
stop the server.

Linux and macOS (`x86_64` and `aarch64`):

```sh
curl -fsSL https://raw.githubusercontent.com/MrAdhit/speedtester/main/server/run.sh | sh
curl -fsSL https://raw.githubusercontent.com/MrAdhit/speedtester/main/server/run.sh | sh -s -- --listen 0.0.0.0:9000
```

Windows PowerShell (`x86_64`):

```powershell
irm https://raw.githubusercontent.com/MrAdhit/speedtester/main/server/run.ps1 | iex
& ([scriptblock]::Create((irm https://raw.githubusercontent.com/MrAdhit/speedtester/main/server/run.ps1))) --listen 0.0.0.0:9000
```

## Running the server

Download the binary for your system from the
[latest release](https://github.com/MrAdhit/speedtester/releases/latest) and run the binary. For
example, on Linux with an `x86_64` processor:

```sh
curl -fsSL https://github.com/MrAdhit/speedtester/releases/latest/download/speedtester-server-x86_64-unknown-linux-musl -o speedtester-server
chmod +x speedtester-server
./speedtester-server
```

By default, `speedtester-server` binds `[::]:8080` with `set_only_v6(false)`, so the socket accepts
IPv4 and IPv6 connections on TCP port `8080` of every network interface. On startup, the server
prints `Listening on <address>` to stdout.

Options:

- `-l`, `--listen <ADDRESS>`: IP address and port to accept connections on. Defaults to
  `[::]:8080`. Use `0.0.0.0:8080` on a system without IPv6.
- `-h`, `--help`: prints command line help.
- `-V`, `--version`: prints the program version.

Exit codes:

- `1`: binding the listening socket failed or another fatal runtime error occurred.
- `2`: the command line arguments are invalid.

On Unix, `SO_REUSEADDR` is enabled so a restarted server can bind while connections from a previous
process stay in `TIME_WAIT`. When `accept` fails with an error other than `ConnectionAborted` or
`ConnectionReset`, the server prints the error to stderr and waits `1 s` before retrying.

## Testing the speed to the server

Pass the server's address and port to `speedtester`:

```
speedtester speed.example.com:8080
```

Concurrent tests share the server's network bandwidth, so each concurrent test shows a lower speed.

## Protocol

Clients send commands over a TCP connection. The server enables `TCP_NODELAY` on each accepted
connection. A command is one line of at most `64` bytes ending with `\n`. The server answers
commands on one connection sequentially. A client may send the next command before the previous
answer arrives.

| Command | Answer |
|---|---|
| `PING` (for example `PING 0`) | `PONG\n` |
| `DOWNLOAD <bytes>` | `<bytes>` random bytes, repeating after `1 MiB` |
| `UPLOAD <bytes> 0`, followed by content | `OK <bytes>\n` after all content bytes arrive |

The parser splits each command line on ASCII whitespace and reads only the first word for `PING`
and the first two words for `DOWNLOAD` and `UPLOAD`. Any extra words on the line are ignored.

For `UPLOAD`, `<bytes>` includes the command line and its `\n`. For example, `UPLOAD 4096 0\n` is
`14` bytes long, so `4082` content bytes must follow before the server sends `OK 4096\n`. A value
of `<bytes>` smaller than the command line length is rejected as invalid.

The server closes a connection in any of these cases:

- The client closes the connection.
- The client sends an invalid command, a command line longer than `64` bytes, or a line without
  `\n`.
- The client closes the connection before sending all content bytes for `UPLOAD`.
- A socket write returns `0`.
- A single read or write operation transfers no bytes for `30 s`.

## Building

Requires Rust `1.85` or newer. Run these commands in the repository root directory:

```sh
cargo test --package speedtester-server
cargo build --release --package speedtester-server
```

The release binary is written to `target/release/speedtester-server` (or
`target/release/speedtester-server.exe` on Windows) and uses the workspace release profile
(`lto = true`, `codegen-units = 1`, and `strip = true`).
