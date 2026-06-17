//! Minimal Server-Sent Events line buffering shared by the streaming providers.

/// Accumulates raw bytes and yields complete lines.
///
/// Decoding happens only on whole lines, so multi-byte UTF-8 characters are
/// never split across network chunk boundaries (which `from_utf8_lossy` on each
/// raw chunk would corrupt).
pub(crate) struct SseDecoder {
    buf: Vec<u8>,
}

impl SseDecoder {
    pub(crate) fn new() -> Self {
        Self { buf: Vec::new() }
    }

    pub(crate) fn push(&mut self, chunk: &[u8]) {
        self.buf.extend_from_slice(chunk);
    }

    /// Pop the next complete line (newline excluded), or `None` if no full line
    /// is buffered yet. A trailing `\r` (CRLF) is also stripped.
    pub(crate) fn next_line(&mut self) -> Option<String> {
        let nl = self.buf.iter().position(|&b| b == b'\n')?;
        let line: Vec<u8> = self.buf.drain(..=nl).collect();
        let slice = &line[..line.len() - 1];
        let slice = slice.strip_suffix(b"\r").unwrap_or(slice);
        Some(String::from_utf8_lossy(slice).into_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::SseDecoder;

    #[test]
    fn yields_only_complete_lines() {
        let mut d = SseDecoder::new();
        d.push(b"data: hel");
        assert_eq!(d.next_line(), None);
        d.push(b"lo\r\ndata: bye\n");
        assert_eq!(d.next_line().as_deref(), Some("data: hello"));
        assert_eq!(d.next_line().as_deref(), Some("data: bye"));
        assert_eq!(d.next_line(), None);
    }

    #[test]
    fn does_not_split_multibyte_chars_across_chunks() {
        // "é" is 0xC3 0xA9; split it across two pushes.
        let mut d = SseDecoder::new();
        d.push(&[b'd', b'a', b't', b'a', b':', b' ', 0xC3]);
        assert_eq!(d.next_line(), None);
        d.push(&[0xA9, b'\n']);
        assert_eq!(d.next_line().as_deref(), Some("data: \u{e9}"));
    }
}
