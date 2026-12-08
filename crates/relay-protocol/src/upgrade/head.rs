//! Reading a head (a request's or an answer's lines and headers) from a
//! stream, bounded in its bytes and in what parsing it costs, whoever
//! sends it and however slowly.

use super::MAX_HEAD;
use tokio::io::{AsyncRead, AsyncReadExt as _};

/// A head read from a stream, and the bytes that came after it, which
/// are the start of what follows.
pub struct Head {
    pub head: Vec<u8>,
    pub after: Vec<u8>,
}

/// Why no head was read.
#[derive(Debug, PartialEq, Eq)]
pub enum NoHead {
    /// What came isn't HTTP.
    Malformed,
    /// It didn't end within [`MAX_HEAD`] bytes.
    TooLong,
    /// The connection ended before it did, or failed, and how.
    Ended(String),
}

impl std::fmt::Display for NoHead {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            NoHead::Malformed => f.write_str("what came isn't HTTP"),
            NoHead::TooLong => write!(f, "its HTTP head is more than {MAX_HEAD} bytes"),
            NoHead::Ended(how) => write!(f, "the connection ended before its HTTP head did ({how})"),
        }
    }
}

impl std::error::Error for NoHead {}

/// Read a head that `parse` reads (as httparse parses a request or an
/// answer: its length, once it is whole), never more than [`MAX_HEAD`]
/// bytes, and never past the read that ends it. What came is parsed again
/// only when a read brings a byte that ends a line or that no head holds
/// ([`ends_or_breaks_a_line`]): so a head sent a byte at a time costs
/// parses for its lines, not for its bytes, and what isn't HTTP is known
/// as soon as such a byte comes. A head that starts with an empty line is
/// no head: httparse would pass over any number of them, each costing a
/// parse of all before it, and neither end ever sends one. So a head
/// costs at most a parse for each of its lines, of which it has at most
/// [`MAX_HEADERS`](super::MAX_HEADERS) and two more.
pub async fn read_head(
    read: &mut (impl AsyncRead + Unpin),
    parse: impl Fn(&[u8]) -> httparse::Result<usize>,
) -> Result<Head, NoHead> {
    let mut bytes = vec![0u8; MAX_HEAD];
    let mut filled = 0;
    while filled < MAX_HEAD {
        let came = read.read(&mut bytes[filled..]).await.map_err(|e| NoHead::Ended(e.to_string()))?;
        if came == 0 {
            return Err(NoHead::Ended("nothing more came".to_string()));
        }
        let brought = &bytes[filled..filled + came];
        filled += came;
        if matches!(bytes[0], b'\r' | b'\n') {
            return Err(NoHead::Malformed);
        }
        if !brought.iter().copied().any(ends_or_breaks_a_line) {
            continue;
        }
        match parse(&bytes[..filled]) {
            Ok(httparse::Status::Complete(length)) => {
                let after = bytes[length..filled].to_vec();
                bytes.truncate(length);
                return Ok(Head { head: bytes, after });
            }
            Ok(httparse::Status::Partial) => {}
            Err(_) => return Err(NoHead::Malformed),
        }
    }
    Err(NoHead::TooLong)
}

/// Whether `byte` ends a head's line (a line feed) or is one no head
/// holds (a control character other than a tab or a carriage return).
fn ends_or_breaks_a_line(byte: u8) -> bool {
    byte.is_ascii_control() && byte != b'\t' && byte != b'\r'
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::upgrade::{MAX_HEADERS, PATH};

    /// How far an answer's head has come.
    fn answer_head(bytes: &[u8]) -> httparse::Result<usize> {
        httparse::Response::new(&mut [httparse::EMPTY_HEADER; MAX_HEADERS]).parse(bytes)
    }

    /// How far a request's head has come.
    fn request_head(bytes: &[u8]) -> httparse::Result<usize> {
        httparse::Request::new(&mut [httparse::EMPTY_HEADER; MAX_HEADERS]).parse(bytes)
    }

    /// What reading a head from `read` came to, within a second: a parser
    /// that waits for more where it should have refused fails here, and
    /// never hangs.
    async fn within_a_second(read: &mut (impl AsyncRead + Unpin)) -> Result<Head, NoHead> {
        let read = tokio::time::timeout(std::time::Duration::from_secs(1), read_head(read, answer_head)).await;
        read.expect("the head was still waited for after a second")
    }

    #[tokio::test]
    async fn what_isnt_a_head_is_known_at_once_and_none_is_more_than_its_most() {
        // Not HTTP, though it never ends a line and the stream stays open:
        // known from the first read.
        let (mut junk, mut rest) = tokio::io::duplex(64);
        tokio::io::AsyncWriteExt::write_all(&mut rest, b"\x16\x03\x01 not a head").await.unwrap();
        assert_eq!(within_a_second(&mut junk).await.err(), Some(NoHead::Malformed));
        // A head that would end one byte past the most, and one that ends
        // at it, whole or with its last byte in a read of its own.
        let filler = "a".repeat(MAX_HEAD - "HTTP/1.1 101 x\r\nX: \r\n\r\n".len() + 1);
        let long = format!("HTTP/1.1 101 x\r\nX: {filler}\r\n\r\n");
        assert_eq!(within_a_second(&mut long.as_bytes()).await.err(), Some(NoHead::TooLong));
        assert_eq!(within_a_second(&mut last_byte_apart(&long)).await.err(), Some(NoHead::TooLong));
        let fits = format!("HTTP/1.1 101 x\r\nX: {}\r\n\r\n", &filler[1..]);
        assert_eq!(within_a_second(&mut fits.as_bytes()).await.unwrap().head.len(), MAX_HEAD);
        assert_eq!(within_a_second(&mut last_byte_apart(&fits)).await.unwrap().head.len(), MAX_HEAD);
        let cut = within_a_second(&mut &b"HTTP/1.1 101 Switching\r\n"[..]).await;
        assert!(matches!(cut, Err(NoHead::Ended(_))), "{:?}", cut.err());
    }

    /// `text` in two reads: all but its last byte, then that byte.
    fn last_byte_apart(text: &str) -> impl AsyncRead + Unpin + '_ {
        let (most, last) = text.as_bytes().split_at(text.len() - 1);
        most.chain(last)
    }

    /// A stream that gives `bytes` one a read, as a slow sender does.
    struct ByteByByte(Vec<u8>, usize);

    impl AsyncRead for ByteByByte {
        fn poll_read(
            mut self: std::pin::Pin<&mut Self>,
            _: &mut std::task::Context<'_>,
            into: &mut tokio::io::ReadBuf<'_>,
        ) -> std::task::Poll<std::io::Result<()>> {
            if let Some(&byte) = self.0.get(self.1) {
                into.put_slice(&[byte]);
                self.1 += 1;
            }
            std::task::Poll::Ready(Ok(()))
        }
    }

    #[tokio::test]
    async fn a_head_sent_a_byte_at_a_time_is_parsed_once_a_line() {
        let filler = "a".repeat(MAX_HEAD - "HTTP/1.1 101 x\r\nX: \r\n\r\n".len());
        let head = format!("HTTP/1.1 101 x\r\nX: {filler}\r\n\r\n");
        let (read, parses) = slowly(head.into_bytes(), answer_head).await;
        assert_eq!(read.unwrap().head.len(), MAX_HEAD);
        // Its three lines' ends, not its 8192 bytes.
        assert_eq!(parses, 3);
    }

    /// What reading `bytes` sent a byte at a time with `parse` came to,
    /// and how many parses it cost.
    async fn slowly(bytes: Vec<u8>, parse: fn(&[u8]) -> httparse::Result<usize>) -> (Result<Head, NoHead>, usize) {
        let parses = std::cell::Cell::new(0);
        let counting = |bytes: &[u8]| {
            parses.set(parses.get() + 1);
            parse(bytes)
        };
        let mut sent = ByteByByte(bytes, 0);
        let reading = read_head(&mut sent, counting);
        let read =
            tokio::time::timeout(std::time::Duration::from_secs(1), reading).await.expect("still read after 1 s");
        (read, parses.get())
    }

    #[tokio::test]
    async fn a_head_of_empty_lines_is_refused_at_its_first_byte() {
        // httparse passes over empty lines before a head and asks for more,
        // so each of these would cost a parse of all that came before it.
        for parse in [answer_head, request_head] {
            for empty in [&b"\n"[..], b"\r\n"] {
                let (read, parses) = slowly(empty.repeat(MAX_HEAD / empty.len()), parse).await;
                assert_eq!(read.err(), Some(NoHead::Malformed));
                assert!(parses <= 1, "{parses} parses");
            }
        }
    }

    #[tokio::test]
    async fn a_head_of_many_short_lines_costs_no_more_parses_than_a_head_has_lines() {
        let request = format!("GET {} HTTP/1.1\r\n{}", "X: 1\r\n".repeat(MAX_HEAD / 6), PATH);
        let (read, parses) = slowly(request.into_bytes(), request_head).await;
        assert_eq!(read.err(), Some(NoHead::Malformed));
        // Its request line and its headers, up to one past the most.
        assert!(parses <= MAX_HEADERS + 2, "{parses} parses");
    }
}
