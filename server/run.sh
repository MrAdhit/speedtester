#!/bin/sh
# Downloads the latest `speedtester-server` release binary for Linux or macOS (`x86_64` or
# `aarch64`) into a temporary directory, runs the binary with any given arguments, and deletes the
# directory on exit.
#
#   curl -fsSL https://raw.githubusercontent.com/MrAdhit/speedtester/main/server/run.sh | sh
#   curl -fsSL https://raw.githubusercontent.com/MrAdhit/speedtester/main/server/run.sh | \
#     sh -s -- --listen 0.0.0.0:9000

set -eu

download_url="https://github.com/MrAdhit/speedtester/releases/latest/download"

fail() {
    echo "$1" >&2
    exit 1
}

main() {
    case "$(uname -s)" in
        Linux) system="unknown-linux-musl" ;;
        Darwin) system="apple-darwin" ;;
        *) fail "There is no speedtester-server for $(uname -s)." ;;
    esac
    case "$(uname -m)" in
        x86_64 | amd64) processor="x86_64" ;;
        aarch64 | arm64) processor="aarch64" ;;
        *) fail "There is no speedtester-server for $(uname -m) processors." ;;
    esac

    temporary_directory="$(mktemp -d)"
    trap 'rm -rf "$temporary_directory"' EXIT
    trap 'exit 130' INT
    trap 'exit 143' TERM HUP

    program="$temporary_directory/speedtester-server"
    curl -fsSL "$download_url/speedtester-server-$processor-$system" -o "$program"
    chmod +x "$program"

    # Run the server in the background because the shell reacts to signals during `wait`, but not
    # while it runs a program in the foreground.
    "$program" "$@" &
    server=$!
    trap 'kill "$server" 2> /dev/null || true; rm -rf "$temporary_directory"' EXIT
    wait "$server"
}

# Call `main` last so a truncated download stops before running any commands.
main "$@"
