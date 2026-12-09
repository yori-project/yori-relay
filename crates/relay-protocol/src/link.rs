//! One connection between a machine and a relay, as both ends use it:
//! frames out and frames in ([`crate::frame`]), over QUIC or over TLS on
//! TCP, in the major the connection settled before its first frame
//! ([`crate::major`]). The stream carries control frames, in order and never lost. A
//! packet goes in a QUIC datagram where the connection has them and the
//! packet fits, and on the stream otherwise, so the two transports carry
//! the same frames; one that must not be lost goes on the stream
//! whatever the connection, and a control frame said in turn after it is
//! read after it ([`Sender::control_after_packets`]).
//!
//! Nothing here waits on the other end. A packet that can't be queued is
//! dropped, as a network drops it. A control frame is never dropped while
//! the connection lasts: an end that lets [`CONTROL_QUEUE`] of them pile
//! up isn't reading, and the connection is ended, so both ends start
//! again from nothing rather than carry on with different ideas of what
//! was said. The one wait is for frames this end says all at once, more
//! than the queue may hold ([`Sender::control_all`]): each waits its
//! turn, leaving half the queue for frames said meanwhile, and only an
//! end that takes none for [`frame::SILENT_FOR`] isn't reading.

use crate::frame::{self, Coded, Decoded, DialId, MAX_FRAME, MAX_PACKET, Wire};
use crate::major::Major;
use bytes::{Bytes, BytesMut};
use futures_util::{FutureExt as _, StreamExt as _};
use std::marker::PhantomData;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::{Notify, mpsc};
use tokio_util::codec::{FramedRead, LengthDelimitedCodec, LengthDelimitedCodecError};
use tokio_util::sync::CancellationToken;

/// Control frames waiting to be written. An end that lets this many pile
/// up isn't reading.
const CONTROL_QUEUE: usize = 256;

// What a relay says of a place taken over, with the `Proved` before it,
// fits the queue of a connection that has said nothing else yet, with room
// to spare: a statement never cuts the connection it is said on.
const _: () = assert!(frame::MAX_PLACE_DIALS.div_ceil(frame::PLACE_DIALS) + 1 < CONTROL_QUEUE / 2);

/// How much of [`CONTROL_QUEUE`] frames said all at once leave free, for
/// the frames said one at a time meanwhile ([`Sender::control`]), which
/// find the queue full only when the other end isn't reading.
const HEADROOM: usize = CONTROL_QUEUE / 2;

/// Packets waiting to be written to a stream; past it they are dropped,
/// as a network drops them.
const PACKET_QUEUE: usize = 256;

/// How long closing waits for what is queued to be written, and for a
/// QUIC peer to have read it.
const CLOSE_WITHIN: Duration = Duration::from_secs(1);

mod sender;
#[cfg(test)]
pub(crate) mod written;

pub use sender::Sender;
use sender::write_frames;

type Reading = Box<dyn AsyncRead + Send + Unpin>;

/// The two halves of a connection: `Out` frames are sent, `In` received.
pub struct Link<Out, In> {
    pub sender: Sender<Out>,
    pub receiver: Receiver<In>,
}

/// A connection over `read` and `write` in `major`, with `datagrams`
/// when it is QUIC's.
pub fn over<R, W, Out, In>(read: R, write: W, datagrams: Option<quinn::Connection>, major: Major) -> Link<Out, In>
where
    R: AsyncRead + Send + Unpin + 'static,
    W: AsyncWrite + Send + Unpin + 'static,
    Out: Coded + Send + 'static,
{
    let (control, control_queue) = mpsc::channel(CONTROL_QUEUE);
    let (packets, packet_queue) = mpsc::channel(PACKET_QUEUE);
    let taken = Arc::new(Notify::new());
    let queues = sender::Queues { control: control_queue, packets: packet_queue, taken: taken.clone() };
    let writer = tokio::spawn(write_frames(write, queues, major));
    let frames = FramedRead::new(Box::new(read) as Reading, codec());
    let not_reading = CancellationToken::new();
    let datagrams_sent = datagrams.clone();
    Link {
        sender: Sender { control, packets, datagrams: datagrams_sent, not_reading: not_reading.clone(), taken, major },
        receiver: Receiver { frames, held: None, datagrams, writer, not_reading, major, received: PhantomData },
    }
}

/// How frames are told apart on a stream: each after its length.
fn codec() -> LengthDelimitedCodec {
    LengthDelimitedCodec::builder().max_frame_length(MAX_FRAME).new_codec()
}

/// Tests only (the `by-hand` feature): how frames are told apart, for a
/// stream written by hand in an order no machine or relay ever writes.
#[cfg(any(test, feature = "by-hand"))]
pub fn codec_by_hand() -> LengthDelimitedCodec {
    codec()
}

/// What arrived.
#[derive(Debug, PartialEq, Eq)]
pub enum Received<In> {
    Control(In),
    /// A packet on its dial, and how it came.
    Packet(DialId, Bytes, Carried),
    /// A control frame of a kind this end doesn't know, from a newer end:
    /// its kind's number in the connection's major ([`Decoded::Unknown`]),
    /// and its `length` in bytes. Its fields are never read.
    Unknown {
        kind: u32,
        length: usize,
    },
}

/// How a packet came: a relay passes one on the way it came, so a packet
/// the other end sent on the stream, never lost and in order with its
/// control frames, stays so to the far end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Carried {
    Datagram,
    Stream,
}

/// Why a connection is over, as its receiving half found it: a relay
/// keeps the place of a holder that went quiet or stopped reading, and not
/// one that sent what is no frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WhyOver {
    /// The other end hung up, or the transport failed or went silent.
    Closed,
    /// The other end sent something that is no frame, or a frame of a kind
    /// this end knows that can't be read, and this end hung up on it.
    Unreadable,
    /// The other end let this end's control frames pile up unread, and
    /// this end hung up on it.
    NotReading,
}

/// The receiving half. Dropping it ends the connection.
pub struct Receiver<In> {
    frames: FramedRead<Reading, LengthDelimitedCodec>,
    /// A control frame read while a packet that came before it was still
    /// to be read: given next.
    held: Option<Received<In>>,
    datagrams: Option<quinn::Connection>,
    writer: tokio::task::JoinHandle<()>,
    not_reading: CancellationToken,
    major: Major,
    received: PhantomData<In>,
}

impl<In: Coded> Receiver<In> {
    /// The next frame or packet, or why the connection is over. A packet
    /// that is empty or more than [`MAX_PACKET`] is passed over.
    /// Cancel-safe.
    ///
    /// A packet that had come by the time a control frame is read is given
    /// first, the frame next: what the other end sent before a frame
    /// (a connection's close before `Leaving`, a packet before `Ended`) is
    /// never read after it for having come another way.
    pub async fn next(&mut self) -> Result<Received<In>, WhyOver> {
        if let Some(held) = self.held.take() {
            return Ok(held);
        }
        loop {
            tokio::select! {
                read = self.frames.next() => if let Some(received) = from_stream(read, self.major)? {
                    return Ok(self.packet_before(received));
                },
                () = self.not_reading.cancelled() => return Err(WhyOver::NotReading),
                datagram = next_datagram(self.datagrams.as_ref()) => {
                    if let Some((dial, packet)) = frame::from_datagram(&datagram.ok_or(WhyOver::Closed)?) {
                        return Ok(Received::Packet(dial, packet, Carried::Datagram));
                    }
                }
            }
        }
    }
}

impl<In> Receiver<In> {
    /// `received`, read from the stream, unless it is a control frame (of
    /// a kind known or not) and a packet has come in a datagram meanwhile:
    /// then that packet, the frame held for the next read.
    fn packet_before(&mut self, received: Received<In>) -> Received<In> {
        if let Received::Packet(..) = received {
            return received;
        }
        let ready = self.datagrams.as_ref().and_then(|connection| connection.read_datagram().now_or_never());
        match ready.and_then(Result::ok).and_then(|datagram| frame::from_datagram(&datagram)) {
            Some((dial, packet)) => {
                self.held = Some(received);
                Received::Packet(dial, packet, Carried::Datagram)
            }
            None => received,
        }
    }
}

/// What one read from the stream brings in `major`: a frame, a frame of an
/// unknown kind or a packet, nothing (a packet passed over), or the end.
fn from_stream<In: Coded>(
    read: Option<std::io::Result<BytesMut>>,
    major: Major,
) -> Result<Option<Received<In>>, WhyOver> {
    let bytes = match read {
        Some(Ok(bytes)) => bytes,
        Some(Err(error)) if is_no_frame(&error) => return Err(WhyOver::Unreadable),
        Some(Err(_)) | None => return Err(WhyOver::Closed),
    };
    let frame = match In::decode(&bytes, major) {
        Decoded::Frame(frame) => frame,
        Decoded::Unknown { kind } => return Ok(Some(Received::Unknown { kind, length: bytes.len() })),
        Decoded::Unreadable => return Err(WhyOver::Unreadable),
    };
    Ok(match frame {
        Wire::Control(frame) => Some(Received::Control(frame)),
        Wire::Packet { dial, packet } if (1..=MAX_PACKET).contains(&packet.len()) => {
            Some(Received::Packet(dial, packet, Carried::Stream))
        }
        Wire::Packet { .. } => None,
    })
}

/// Whether a read failed for a length no frame has: the other end's
/// doing, where any other failure is the transport's.
fn is_no_frame(error: &std::io::Error) -> bool {
    error.get_ref().is_some_and(|inner| inner.is::<LengthDelimitedCodecError>())
}

impl<In> Receiver<In> {
    /// End the connection once what is queued is written: for the last
    /// word to a machine being turned away. Every [`Sender`] must be
    /// dropped first, or what is queued isn't waited for.
    pub async fn close(mut self) {
        if tokio::time::timeout(CLOSE_WITHIN, &mut self.writer).await.is_err() {
            self.writer.abort();
        }
        if let Some(connection) = &self.datagrams {
            // Written isn't read: a QUIC peer that got it hangs up first.
            let _ = tokio::time::timeout(CLOSE_WITHIN, connection.closed()).await;
        }
    }
}

impl<In> Drop for Receiver<In> {
    fn drop(&mut self) {
        self.writer.abort();
        if let Some(connection) = &self.datagrams {
            connection.close(quinn::VarInt::from_u32(0), b"");
        }
    }
}

/// The connection's next datagram: never, for one without datagrams;
/// `None` once it is over.
async fn next_datagram(connection: Option<&quinn::Connection>) -> Option<Bytes> {
    match connection {
        Some(connection) => connection.read_datagram().await.ok(),
        None => std::future::pending().await,
    }
}

#[cfg(test)]
mod tests;
