//! One compact JSON object per line, UTF-8, at most `MAX_LINE` bytes.

use std::io::{self, BufRead, BufReader, Read, Write};

use serde::Serialize;
use serde::de::DeserializeOwned;

pub const MAX_LINE: usize = 16 * 1024 * 1024;

pub fn write_msg<W: Write, T: Serialize>(w: &mut W, msg: &T) -> io::Result<()> {
    let mut s = serde_json::to_string(msg).map_err(io::Error::other)?;
    s.push('\n');
    w.write_all(s.as_bytes())?;
    w.flush()
}

pub struct LineReader<R: Read> {
    inner: BufReader<R>,
}

impl<R: Read> LineReader<R> {
    pub fn new(r: R) -> Self {
        Self { inner: BufReader::new(r) }
    }

    /// `Ok(None)` on EOF at a line boundary; `UnexpectedEof` for a partial last line;
    /// `InvalidData` for bad JSON or a line longer than `MAX_LINE`.
    #[allow(clippy::should_implement_trait)]
    pub fn next<T: DeserializeOwned>(&mut self) -> io::Result<Option<T>> {
        let mut buf = Vec::new();
        // Read at most MAX_LINE + 1 bytes (line plus its newline) so we never buffer more.
        let n = (&mut self.inner).take(MAX_LINE as u64 + 1).read_until(b'\n', &mut buf)?;
        if n == 0 {
            return Ok(None);
        }
        if buf.last() != Some(&b'\n') {
            if buf.len() > MAX_LINE {
                return Err(io::Error::new(io::ErrorKind::InvalidData, "line too long"));
            }
            return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "partial line"));
        }
        buf.pop();
        if buf.len() > MAX_LINE {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "line too long"));
        }
        serde_json::from_slice(&buf)
            .map(Some)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ipc::proto::ClientMsg;
    use std::io::{Cursor, ErrorKind};

    #[test]
    fn framing_reads_lines_and_eof() {
        let mut buf = Vec::new();
        write_msg(&mut buf, &ClientMsg::Show).unwrap();
        write_msg(&mut buf, &ClientMsg::Attach { pid: 1, version: "x".into() }).unwrap();
        let mut r = LineReader::new(Cursor::new(buf));
        assert_eq!(r.next::<ClientMsg>().unwrap(), Some(ClientMsg::Show));
        assert_eq!(r.next::<ClientMsg>().unwrap(), Some(ClientMsg::Attach { pid: 1, version: "x".into() }));
        assert_eq!(r.next::<ClientMsg>().unwrap(), None);
        let mut r = LineReader::new(Cursor::new(br#"{"type":"show"}"#.to_vec()));
        assert_eq!(r.next::<ClientMsg>().unwrap_err().kind(), ErrorKind::UnexpectedEof);
    }

    #[test]
    fn framing_rejects_bad_json_and_oversize() {
        for bad in [&b"{nope}\n"[..], &b"{\"type\":\"bogus\"}\n"[..]] {
            let mut r = LineReader::new(Cursor::new(bad.to_vec()));
            assert_eq!(r.next::<ClientMsg>().unwrap_err().kind(), ErrorKind::InvalidData);
        }
        let mut big = vec![b' '; MAX_LINE + 1];
        big.push(b'\n');
        let mut r = LineReader::new(Cursor::new(big));
        assert_eq!(r.next::<ClientMsg>().unwrap_err().kind(), ErrorKind::InvalidData);
    }
}
