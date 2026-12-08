//! Opening a link to a relay over TLS on TCP, on a stream the caller
//! opened: TLS, end to end with the relay, then the HTTPS request that
//! switches it to the relay's frames ([`crate::upgrade`]), and the bytes
//! the TLS session exports for the proof ([`crate::proof`]). Nothing here
//! waits on a clock or decides what a failure means: each comes back as it
//! happened, for the caller to sort.

use crate::frame::{FromRelay, ToRelay};
use crate::link::{self, Link};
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
/// request that switches to the relay protocol: the link, and what the
/// TLS session exports for the proof.
pub async fn over_stream<S>(
    stream: S,
    host: &str,
    port: u16,
    tls: rustls::ClientConfig,
) -> Result<(Link<ToRelay, FromRelay>, Exported), Opening>
where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let name = ServerName::try_from(host.to_string())
        .map_err(|e| Opening::Name(format!("{host} is no name for a relay: {e}")))?;
    let mut stream =
        tokio_rustls::TlsConnector::from(Arc::new(tls)).connect(name, stream).await.map_err(Opening::Tls)?;
    let after = switch(&mut stream, host, port).await?;
    let exported = stream.get_ref().1.export_keying_material([0u8; EXPORTED], EXPORT_LABEL, None);
    let exported = exported.map_err(Opening::Export)?;
    let (receive, send) = tokio::io::split(stream);
    Ok((link::over(std::io::Cursor::new(after).chain(receive), send, None), Exported::new(exported)))
}

/// Ask the relay `host` on `port` to switch `stream` to its protocol:
/// what came after its answer, the start of its frames.
async fn switch<S>(stream: &mut S, host: &str, port: u16) -> Result<Vec<u8>, Opening>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let request = upgrade::request(host, port);
    stream.write_all(request.as_bytes()).await.map_err(Opening::Request)?;
    let read = answer::read_answer(stream).await.map_err(Opening::Answer)?;
    answer::switched(&read.head).map_err(Opening::Switch)?;
    Ok(read.after)
}
