#!/bin/sh
# Downloads the latest `speedtester` release binary for Linux or macOS (`x86_64` or `aarch64`) into
# a temporary directory, runs the binary with any given arguments, and deletes the directory on
# exit.
#
#   curl -fsSL https://raw.githubusercontent.com/MrAdhit/speedtester/main/run.sh | sh
#   curl -fsSL https://raw.githubusercontent.com/MrAdhit/speedtester/main/run.sh | \
#     sh -s -- Tokyo --servers 1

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
        *) fail "There is no speedtester for $(uname -s)." ;;
    esac
    case "$(uname -m)" in
        x86_64 | amd64) processor="x86_64" ;;
        aarch64 | arm64) processor="aarch64" ;;
        *) fail "There is no speedtester for $(uname -m) processors." ;;
    esac

    temporary_directory="$(mktemp -d)"
    trap 'rm -rf "$temporary_directory"' EXIT
    trap 'exit 130' INT
    trap 'exit 143' TERM HUP

    program="$temporary_directory/speedtester"
    curl -fsSL "$download_url/speedtester-$processor-$system" -o "$program"
    chmod +x "$program"

    # When `run.sh` is piped to `sh`, stdin is the script instead of the terminal. Connect stdin to
    # `/dev/tty` when stdout is a terminal and `/dev/tty` can be opened so quit keys work.
    if [ -t 1 ] && (: < /dev/tty) 2> /dev/null; then
        "$program" "$@" < /dev/tty
    else
        "$program" "$@" < /dev/null
    fi
}

# Call `main` last so a truncated download stops before running any commands.
main "$@"
