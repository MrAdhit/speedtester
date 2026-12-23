# speedtester

`speedtester` measures download and upload speed to Ookla speed test servers in one or more places
during one run. `speedtester` uses the plain TCP protocol of those servers and stops each
measurement once the speed stabilizes or after `15 s`.

`speedtester` can also test a server running [`speedtester-server`](server/README.md).

## Run without installing

The scripts below download the latest release binary into a temporary directory or file, run the
binary with any arguments passed to the script, and delete the binary on exit.

Linux and macOS (`x86_64` and `aarch64`):

```sh
curl -fsSL https://raw.githubusercontent.com/MrAdhit/speedtester/main/run.sh | sh
curl -fsSL https://raw.githubusercontent.com/MrAdhit/speedtester/main/run.sh | sh -s -- Tokyo --servers 1
```

When piped to `sh` with stdout connected to a terminal, `run.sh` connects stdin to `/dev/tty` so
interactive quit keys work. Otherwise, `run.sh` connects stdin to `/dev/null`.

Windows PowerShell (`x86_64`):

```powershell
irm https://raw.githubusercontent.com/MrAdhit/speedtester/main/run.ps1 | iex
& ([scriptblock]::Create((irm https://raw.githubusercontent.com/MrAdhit/speedtester/main/run.ps1))) Tokyo --servers 1
```

## Usage

```
speedtester [OPTIONS] [PLACE]...
```

Examples:

```
speedtester
speedtester Tokyo "New York" Germany
speedtester "Sydney, AU"
speedtester --servers 1 Tokyo
speedtester speed.example.com:8080 Tokyo
```

Arguments and options:

- `PLACE`: city names, country names, or server addresses in `host:port` format. Any argument whose
  text after the last `:` parses as a `u16` port (`0` to `65535`) is treated as a server address
  and passed directly to `TcpStream::connect`. IPv6 addresses use brackets, such as
  `[2001:db8::1]:8080`. When `PLACE` is omitted, `speedtester` tests the closest servers followed
  by `Singapore`, `Tokyo, JP`, `Sydney, AU`, `Frankfurt, DE`, `New York, US`, and `São Paulo, BR`.
  A later default place is skipped when its lowest-latency server has the same `location` as an
  earlier place's lowest-latency server.
- `-s`, `--servers <COUNT>`: number of servers to test in each place. Accepts integers from `1` to
  `50`. Defaults to `3`.
- `-h`, `--help`: prints command line help.
- `-V`, `--version`: prints the program version.

When both stdin and stdout are terminals, `speedtester` draws an inline table that redraws every
`100 ms` (or sooner on a terminal event) and stays in terminal history on exit. Press `Ctrl+C`,
`q`, or `Esc` to quit early.

When either stdin or stdout is not a terminal, `speedtester` waits until all tests finish and
prints tab-separated rows to stdout.

Exit codes:

- `0`: every row finished without an error.
- `1`: at least one row ended with an error, or a terminal I/O error occurred.
- `2`: the command line arguments are invalid.
- `130`: the user pressed `Ctrl+C`, `q`, or `Esc` in the terminal table.

## Reading the results

Columns:

- `Location`: the server's `"{city}, {country_code}"` value, `Closest server` or the requested
  `PLACE` if discovery fails, or the address string for a `host:port` argument. In the terminal
  table, consecutive rows with the same `Location` leave the `Location` cell blank.
- `Server`: the server `sponsor` name. Empty for a `host:port` argument.
- `Latency`: median ping round-trip time in whole milliseconds (`ms`, truncated).
- `Download` and `Upload`: speeds in decimal units (`1,000,000` bits/s per `Mbps` and `1,000`
  `Mbps` per `Gbps`). Values below `999.95` `Mbps` use one decimal place with `Mbps`. Values at or
  above `999.95` `Mbps` use two decimal places with `Gbps`.

In the terminal table, dimmed speeds are still being measured. Error rows replace the columns after
`Location` with the error message.

Plain-text output starts with the header `Location\tServer\tLatency\tDownload\tUpload`. Each error
row prints two columns: `<location>\t<error>`.

A finished speed followed by `*` did not stabilize within `15 s`. When any row has `*`, the line
`* Not stable within the time limit` appears below the output (after one blank line in the terminal
table, or on the next line in plain-text output).

## How a speed is measured

1. **Server search.** A `host:port` argument is used directly as one server. For every other
   `PLACE`, `speedtester` sends an HTTP GET request to `https://www.speedtest.net/api/js/servers`
   with `engine=js`, `limit=100`, `search=<query>`, a `10 s` timeout, and
   `User-Agent: speedtest-client/<version>`. For `Closest server`, `<query>` is empty. For a named
   `PLACE` containing a comma, `<query>` is the trimmed text before the first comma. Every
   comma-separated part of `PLACE` (trimmed, case-insensitive) must equal the server's `country`
   field, equal the server's `cc` field, or match the prefix of a `", "`-separated part of the
   server's `name` field. If that filter leaves no servers and `PLACE` contains no comma, the
   unfiltered API results are kept. Server search and latency ranking run concurrently for all
   places before any speed test starts.
2. **Latency ranking.** In each place, `speedtester` opens TCP connections (with a `5 s` connect
   timeout and `TCP_NODELAY`) to up to `max(10, 2 * COUNT)` leading candidates. Each candidate
   receives `5` sequential `PING <number>\n` commands and must answer each command with a line
   starting with `PONG`. The deadline starts at `5 s`. Once `COUNT` candidates respond, the
   deadline is capped at twice the elapsed time since ranking started. Reachable servers are sorted
   by median round-trip time. Up to `COUNT` servers are tested one after another. Any remaining
   reachable servers act as replacements when a server's test fails.
3. **Sampling.** Places and servers run sequentially, and download runs before upload on each
   server, so transfers do not share the link. Each sample lasts `10` times the server's measured
   latency, clamped between `200 ms` and `1 s`. Samples taken before the first transferred byte are
   skipped. A connection that closes or errors mid-test reconnects after `200 ms`. If no bytes
   transfer for `5 s`, the measurement fails with an error.
4. **Connection scaling and stability.** The first download measurement and the first upload
   measurement start with `1` connection. Each sample strictly above the current peak becomes the
   new peak, resets the count of consecutive non-peak samples, records the current connection
   count, and doubles the connection count up to `32` (unless `15 s` have already elapsed). Errors
   while opening extra connections are ignored so existing connections continue. When `3`
   consecutive samples are at or below the peak, the measurement ends and returns the mean of the
   peak and those `3` samples.
5. **Carryover and time limit.** Each later measurement in the same direction starts with the
   connection count recorded at the peak of the previous finished measurement in that direction,
   even if the other direction on that server later fails. When a sample finishes and at least
   `15 s` have elapsed since the measurement started (right after opening the first connection),
   the measurement ends and returns the mean of the peak and all samples after the peak, marked
   with `*`.

Example (in `Mbps`): samples `10, 50, 150, 200, 210, 300, 310, 300, 305, 301` peak at `310`. The
next `3` samples are at or below `310`, so the measurement returns the mean of `310`, `300`, `305`,
and `301`, which is `304.0 Mbps`.

During downloads, `speedtester` sends `DOWNLOAD 100000000000\n`, reads into a `256 KiB` buffer, and
counts every received byte. During uploads, `speedtester` sends random ASCII alphanumeric bytes
from a `1 MiB` buffer generated once per process and counts only bytes confirmed by `OK <bytes>`
lines from the server. Bytes queued in the operating system send buffer are not counted until
confirmed. Upload chunk size starts at `4 KiB` and updates after each sample to
`sample_bytes / (connection_count * 32)`, clamped between `4 KiB` and `1 MiB`.

## Building

Requires Rust `1.88` or newer.

```sh
cargo test --workspace
cargo build --release --workspace
```

The release binaries are written to `target/release/speedtester` and
`target/release/speedtester-server` (with `.exe` on Windows) and are compiled with `lto = true`,
`codegen-units = 1`, and `strip = true`. Without `--workspace`, Cargo builds and tests only
`speedtester`.

The workflow in `.github/workflows/release.yml` runs `cargo test --locked --workspace` and builds
release binaries of both programs for `x86_64-pc-windows-msvc`, `x86_64-unknown-linux-musl`,
`aarch64-unknown-linux-musl`, `x86_64-apple-darwin`, and `aarch64-apple-darwin` on
`workflow_dispatch` and on pushes of `v*` tags. Tag pushes also publish the binaries as a GitHub
release.
