//! Parses command lines sent by clients.

#[derive(Debug, PartialEq)]
pub enum Command {
    /// `PING`: sends `PONG\n`. Extra words after `PING` are ignored.
    Ping,
    /// `DOWNLOAD <bytes>`: sends `bytes` bytes. Extra words after `<bytes>` are ignored.
    Download { bytes: u64 },
    /// `UPLOAD <bytes>`: reads `content_bytes` bytes, then sends `OK <bytes>\n`. Extra words
    /// after `<bytes>` are ignored.
    Upload {
        /// Size announced by the client, including the command line and its line ending.
        bytes: u64,
        /// Bytes expected after the command line.
        content_bytes: u64,
    },
}

impl Command {
    /// Parses `line`, which must include its line ending so `UPLOAD` can subtract `line.len()`.
    pub fn parse(line: &str) -> Option<Self> {
        let mut words = line.split_ascii_whitespace();
        match words.next()? {
            "PING" => Some(Self::Ping),
            "DOWNLOAD" => {
                let bytes = words.next()?.parse().ok()?;
                Some(Self::Download { bytes })
            }
            "UPLOAD" => {
                let bytes: u64 = words.next()?.parse().ok()?;
                let content_bytes = bytes.checked_sub(line.len() as u64)?;
                Some(Self::Upload {
                    bytes,
                    content_bytes,
                })
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn valid_commands_are_parsed() {
        assert_eq!(Command::parse("PING 3\n"), Some(Command::Ping));
        assert_eq!(
            Command::parse("DOWNLOAD 100000000000\n"),
            Some(Command::Download {
                bytes: 100_000_000_000
            })
        );
    }

    #[test]
    fn the_size_of_an_upload_includes_the_command_line() {
        assert_eq!(
            Command::parse("UPLOAD 4096 0\n"),
            Some(Command::Upload {
                bytes: 4096,
                content_bytes: 4082
            })
        );
        assert_eq!(Command::parse("UPLOAD 5 0\n"), None);
    }

    #[test]
    fn invalid_commands_are_rejected() {
        for line in ["\n", "GET / HTTP/1.1\r\n", "DOWNLOAD\n", "DOWNLOAD -1\n"] {
            assert_eq!(Command::parse(line), None, "{line:?} should be rejected");
        }
    }
}
