//! Opening a link to a relay over TLS on TCP, on a stream the caller
//! opened: TLS, end to end with the relay, then the HTTPS request that
//! switches it to the relay's frames in a major both speak
//! ([`crate::upgrade`]), and the bytes
//! the TLS session exports for the proof ([`crate::proof`]). Nothing here
//! waits on a clock or decides what a failure means: each comes back as it
//! happened, for the caller to sort.

use crate::frame::{FromRelay, ToRelay};
use crate::link::{self, Link};
use crate::major::Major;
use crate::proof::{EXPORT_LABEL, EXPORTED, Exported};
use crate::upgrade;
use crate::upgrade::answer::{self, NotSwitched};
use crate::upgrade::head::NoHead;
use rustls::pki_types::ServerName;
use std::sync::Arc;
use tokio::io::{AsyncRead, AsyncReadExt as _, AsyncWrite, AsyncWriteExt as _};

/// Why TLS on a stream to a relay gave no link.
pub enum Opening {
    /// The relay's host isn't a name TLS can check, in words.
    Name(String),
    /// The TLS handshake failed: its `rustls::Error` is inside.
    Tls(std::io::Error),
    /// The request couldn't be written.
    Request(std::io::Error),
    /// No answer came that could be read.
    Answer(NoHead),
    /// The answer didn't switch to the relay's frames.
    Switch(NotSwitched),
    /// The TLS session exported nothing.
    Export(rustls::Error),
}

/// TLS under `tls` on `stream` to the relay `host` on `port`, then the
/// request that switches to the relay protocol in one of the majors it
/// `offers`, newest first: the link, in the major the relay chose, and what
/// the TLS session exports for the proof.
pub async fn over_stream<S>(
    stream: S,
    host: &str,
    port: u16,
    tls: rustls::ClientConfig,
    offers: &[Major],
) -> Result<(Link<ToRelay, FromRelay>, Exported), Opening>
where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let name = ServerName::try_from(host.to_string())
        .map_err(|e| Opening::Name(format!("{host} is no name for a relay: {e}")))?;
    let mut stream =
        tokio_rustls::TlsConnector::from(Arc::new(tls)).connect(name, stream).await.map_err(Opening::Tls)?;
    let (major, after) = switch(&mut stream, (host, port), offers).await?;
    let exported = stream.get_ref().1.export_keying_material([0u8; EXPORTED], EXPORT_LABEL, None);
    let exported = exported.map_err(Opening::Export)?;
    let (receive, send) = tokio::io::split(stream);
    Ok((link::over(std::io::Cursor::new(after).chain(receive), send, None, major), Exported::new(exported)))
}

/// Ask the relay at `(host, port)` to switch `stream` to its protocol in
/// one of the majors this machine `offers`: the major it switched to, and
/// what came after its answer, the start of its frames.
async fn switch<S>(stream: &mut S, (host, port): (&str, u16), offers: &[Major]) -> Result<(Major, Vec<u8>), Opening>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let request = upgrade::request(host, port, offers);
    stream.write_all(request.as_bytes()).await.map_err(Opening::Request)?;
    let read = answer::read_answer(stream).await.map_err(Opening::Answer)?;
    let major = answer::switched(&read.head, offers).map_err(Opening::Switch)?;
    Ok((major, read.after))
}
