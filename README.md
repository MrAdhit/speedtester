# speedtester

`speedtester` measures download and upload speed to Ookla speed test servers in one or more places
during a single run. It uses the plain TCP protocol of those servers and stops each test once the
speed stabilizes or a time limit expires.

## Run without installing

The scripts below download the latest release binary into a temporary directory or file, run it
with any arguments you pass, and delete it on exit.

Linux and macOS (`x86_64` and `aarch64`):

```sh
curl -fsSL https://raw.githubusercontent.com/MrAdhit/speedtester/main/run.sh | sh
curl -fsSL https://raw.githubusercontent.com/MrAdhit/speedtester/main/run.sh | sh -s -- Tokyo --servers 1
```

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
```

Arguments and options:

- `PLACE`: city or country names to test. When omitted, `speedtester` tests the closest servers
  followed by `Singapore`, `Tokyo, JP`, `Sydney, AU`, `Frankfurt, DE`, `New York, US`, and
  `São Paulo, BR`. A later default place is skipped when its lowest-latency server has the same
  city and country code as an earlier place's lowest-latency server.
- `-s, --servers <COUNT>`: number of servers to test in each place. Accepts integers from `1` to
  `50`. Defaults to `3`.
- `-h, --help`: prints command line help.
- `-V, --version`: prints the program version.

When both stdin and stdout are terminals, `speedtester` draws an inline table that updates every
100 ms and stays in terminal history on exit. Press `Ctrl+C`, `q`, or `Esc` to quit early.

Exit codes:

- `0`: every row finished without an error.
- `1`: at least one row ended with an error.
- `2`: the arguments were invalid.
- `130`: the user quit the terminal table early.

## Reading the results

Columns:

- `Location`: the server's city and country code, or the requested place while discovery runs or
  if discovery fails. In the terminal table, consecutive rows with the same location leave this
  cell blank.
- `Server`: the server sponsor name.
- `Latency`: median ping round-trip time in whole milliseconds (`ms`, truncated).
- `Download` and `Upload`: speeds formatted as `Mbps` below `999.95` Mbps and `Gbps` at or above
  `999.95` Mbps, using decimal units (`1,000,000` bits/s per `Mbps` and `1,000` Mbps per `Gbps`).

In the terminal table, speeds that are still being measured are dimmed.

When either stdin or stdout is not a terminal, `speedtester` waits for all tests to finish and
prints tab-separated rows with the header `Location\tServer\tLatency\tDownload\tUpload`. A row
with an error prints only two columns: `<location>\t<error>`.

A final speed followed by `*` did not stabilize within `15 s`. The line
`* Not stable within the time limit` appears below the output when any row has `*`.

## How a speed is measured

1. **Server search.** For each place, `speedtester` requests up to `100` servers from
   `https://www.speedtest.net/api/js/servers`. Places run concurrently before any speed test
   starts. For a place containing a comma, only the text before the first comma is sent as the
   search query, and all comma-separated parts must match the server's country, country code, or
   the prefix of a comma-separated part of its city name. For a place without a comma, if that
   filter leaves no servers, the unfiltered results from the search API are kept.
2. **Latency ranking.** In each place, `speedtester` opens TCP connections to up to `10` leading
   candidates, or `2 * COUNT` candidates if that is larger. Each candidate receives `5`
   sequential `PING` commands with a `5 s` connect timeout and an overall `5 s` deadline. Once
   `COUNT` candidates respond, the deadline is capped at twice the elapsed time since the start
   of ranking. Reachable servers are sorted by median round-trip time. Up to `COUNT` servers are
   tested one after another, and any remaining reachable servers act as replacements if a test
   fails.
3. **Sampling.** Download and upload tests run sequentially so transfers do not share the link.
   Each speed sample lasts `10` times the server's measured latency, clamped between `200 ms` and
   `1 s`. Samples taken before any byte transfers are skipped. A connection that closes or errors
   mid-test reconnects after `200 ms`. If no bytes transfer for `5 s`, the test fails.
4. **Connection scaling and stability.** The first download test and the first upload test start
   with `1` connection. Each sample strictly above the current peak becomes the new peak, resets
   the count of non-peak samples, records the current connection count, and doubles the
   connection count up to `32` (unless the `15 s` time limit has already elapsed). Extra
   connections that fail to open are ignored. When `3` consecutive samples are at or below the
   peak, the test ends with the mean of the peak and those `3` samples. A test that hits `32`
   connections cannot increase concurrency further.
5. **Carryover and time limit.** Each later test in the same direction starts with the connection
   count recorded at the previous successful test's peak. If `15 s` elapse before `3` consecutive
   samples stay at or below the peak, the test ends and returns the mean of the peak and any
   samples taken after it, marked with `*`.

Example (in Mbps): samples `10, 50, 150, 200, 210, 300, 310, 300, 305, 301` peak at `310`. The
next `3` samples are at or below `310`, so the test ends and returns the mean of `310`, `300`,
`305`, and `301`, which is `304.0 Mbps`.

During uploads, `speedtester` sends random ASCII alphanumeric bytes and counts only bytes
confirmed by `OK` lines from the server. Bytes accepted into the operating system send buffer are
not counted until confirmed. Upload chunk size starts at `4 KiB` and adjusts after each sample to
target `32` chunks per connection per sample, clamped between `4 KiB` and `1 MiB`.

## Building

Requires Rust `1.88` or newer.

```sh
cargo test
cargo build --release
```

The release binary is written to `target/release/speedtester` (or
`target/release/speedtester.exe` on Windows) and is compiled with `lto = true`,
`codegen-units = 1`, and `strip = true`.

The GitHub Actions workflow in `.github/workflows/release.yml` runs `cargo test --locked` and
builds release binaries for Windows (`x86_64`), Linux (`x86_64` and `aarch64` musl), and macOS
(`x86_64` and `aarch64`) on `workflow_dispatch` and on pushes of `v*` tags. Tag pushes also
publish the binaries as a GitHub release.
