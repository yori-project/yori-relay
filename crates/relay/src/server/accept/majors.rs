//! The majors answer: what the relay says on a QUIC connection that settled
//! no major in common, before any proof, so a machine can say which of the
//! two needs updating ([`yori_relay_protocol::majors`]). It names no
//! release, so it says nothing about the relay a scan could use.

use std::time::Duration;
use yori_relay_protocol::majors::Majors;

/// How long the relay waits for the machine to read the answer and close
/// the connection, before closing it itself.
const READ_WITHIN: Duration = Duration::from_secs(1);

/// Say which majors the relay speaks on the stream it opens on
/// `connection`, finish it, and close the connection once the machine has,
/// or after [`READ_WITHIN`].
pub(super) async fn tell(connection: &quinn::Connection) {
    let answer = Majors::spoken_here().encode().expect("the relay's majors answer names no release");
    let told = async {
        let (mut send, _receive) = connection.open_bi().await.ok()?;
        send.write_all(&answer).await.ok()?;
        send.finish().ok()?;
        Some(connection.closed().await)
    };
    let _ = tokio::time::timeout(READ_WITHIN, told).await;
    connection.close(quinn::VarInt::from_u32(0), b"");
}
