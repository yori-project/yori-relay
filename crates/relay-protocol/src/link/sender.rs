//! The sending half of a connection, for as many holders as need it, and
//! the one writer of its stream: control frames go in the order said,
//! never lost while the connection lasts, each ahead of the packets
//! waiting unless said in turn after them; a packet goes in a QUIC
//! datagram where it can, and on the stream otherwise.

use super::{HEADROOM, codec};
use crate::frame::{self, DialId, MAX_PACKET, Wire};
use bytes::Bytes;
use futures_util::SinkExt as _;
use serde::Serialize;
use std::sync::Arc;
use tokio::io::{AsyncWrite, AsyncWriteExt as _};
use tokio::sync::{Notify, mpsc};
use tokio_util::codec::{FramedWrite, LengthDelimitedCodec};
use tokio_util::sync::CancellationToken;

/// The sending half, for as many holders as need it.
pub struct Sender<Out> {
    pub(super) control: mpsc::Sender<Saying<Out>>,
    pub(super) packets: mpsc::Sender<(DialId, Bytes)>,
    pub(super) datagrams: Option<quinn::Connection>,
    /// Set when a control frame found the queue full: the receiving
    /// half then ends the connection.
    pub(super) not_reading: CancellationToken,
    /// Told each time the writer takes a control frame from its queue.
    pub(super) taken: Arc<Notify>,
}

/// A control frame waiting to be written, and where among the packets
/// waiting it goes.
pub(super) enum Saying<Out> {
    /// Ahead of the packets waiting.
    Ahead(Out),
    /// After the packets waiting when the writer takes it, so after every
    /// packet queued before it was said.
    InTurn(Out),
}

impl<Out> Clone for Sender<Out> {
    fn clone(&self) -> Self {
        Sender {
            control: self.control.clone(),
            packets: self.packets.clone(),
            datagrams: self.datagrams.clone(),
            not_reading: self.not_reading.clone(),
            taken: self.taken.clone(),
        }
    }
}

impl<Out> Sender<Out> {
    /// Queue a control frame. If the queue is full the other end isn't
    /// reading, and the connection is ended: its holder's
    /// [`Receiver::next`] gives [`WhyOver::NotReading`]. On a connection
    /// already over nothing happens.
    pub fn control(&self, frame: Out) {
        self.say(Saying::Ahead(frame));
    }

    /// Queue a control frame, as [`Sender::control`] does, to be written
    /// after every packet queued for the stream before it, so the other
    /// end reads them first: a listener's closes before its `Leaving`,
    /// what a relay passed on a dial before it says the dial `Ended`.
    pub fn control_after_packets(&self, frame: Out) {
        self.say(Saying::InTurn(frame));
    }

    fn say(&self, saying: Saying<Out>) {
        if let Err(mpsc::error::TrySendError::Full(_)) = self.control.try_send(saying) {
            self.not_reading.cancel();
        }
    }

    /// Queue control frames this end says all at once, as many as there
    /// are, such as what squaring with a place taken over comes to: each
    /// once the queue has [`HEADROOM`] free, so a burst of this end's own
    /// making is no sign that the other end isn't reading, and a frame
    /// said meanwhile ([`Sender::control`]) still finds room. One that
    /// takes no frame for [`frame::SILENT_FOR`] isn't reading, and the
    /// connection is ended. On a connection already over nothing happens.
    /// Cancel-safe: what wasn't queued yet isn't said.
    pub async fn control_all(&self, frames: impl IntoIterator<Item = Out>) {
        for frame in frames {
            match tokio::time::timeout(frame::SILENT_FOR, self.room()).await {
                Ok(()) => {}
                Err(_) => return self.not_reading.cancel(),
            }
            if self.control.send(Saying::Ahead(frame)).await.is_err() {
                return;
            }
        }
    }

    /// Once the control queue has [`HEADROOM`] free, or the connection is
    /// over.
    async fn room(&self) {
        loop {
            let taken = self.taken.notified();
            tokio::pin!(taken);
            // Waiting from before the queue is looked at, so a frame
            // taken in between still wakes it.
            taken.as_mut().enable();
            if self.control.capacity() >= HEADROOM || self.control.is_closed() {
                return;
            }
            taken.await;
        }
    }

    /// Send a packet on `dial`: in a datagram when there are datagrams
    /// and it fits one, on the stream otherwise. `false`: it was dropped.
    pub fn packet(&self, dial: DialId, packet: &[u8]) -> bool {
        if packet.is_empty() || packet.len() > MAX_PACKET {
            return false;
        }
        let in_stream = match &self.datagrams {
            None => true,
            Some(connection) => match connection.send_datagram(frame::datagram(dial, packet)) {
                Ok(()) => return true,
                Err(quinn::SendDatagramError::ConnectionLost(_)) => return false,
                // The path carries less than a whole packet and its name.
                Err(_) => true,
            },
        };
        in_stream && self.packets.try_send((dial, Bytes::copy_from_slice(packet))).is_ok()
    }

    /// Send a packet on `dial` on the stream whatever the connection: never
    /// lost while the connection lasts, and read before a control frame
    /// said after it with [`Sender::control_after_packets`]. `false`: it
    /// was dropped, past what waits for the stream.
    pub fn packet_on_stream(&self, dial: DialId, packet: &[u8]) -> bool {
        if packet.is_empty() || packet.len() > MAX_PACKET {
            return false;
        }
        self.packets.try_send((dial, Bytes::copy_from_slice(packet))).is_ok()
    }

    /// Where the other end is now, when the connection is QUIC's (it
    /// follows a machine that moves).
    pub fn remote(&self) -> Option<std::net::SocketAddr> {
        self.datagrams.as_ref().map(quinn::Connection::remote_address)
    }
}

/// The one writer of a connection's stream, so frames never interleave:
/// control frames in the order said, each ahead of the packets waiting
/// unless said in turn, `taken` told of each taken from its queue. It
/// ends, closing the stream, when every [`Sender`] is gone or a write
/// fails.
pub(super) async fn write_frames<W, Out>(
    write: W,
    mut control: mpsc::Receiver<Saying<Out>>,
    mut packets: mpsc::Receiver<(DialId, Bytes)>,
    taken: Arc<Notify>,
) where
    W: AsyncWrite + Unpin,
    Out: Serialize,
{
    let mut frames = FramedWrite::new(write, codec());
    loop {
        let written = tokio::select! {
            biased;
            saying = control.recv() => {
                let Some(saying) = saying else { break };
                taken.notify_waiters();
                write_said(&mut frames, saying, &mut packets).await
            }
            Some((dial, packet)) = packets.recv() => write_wire(&mut frames, Wire::<Out>::Packet { dial, packet }).await,
        };
        if !written {
            break;
        }
    }
    let _ = frames.get_mut().shutdown().await;
}

/// Write a control frame, and for one said in turn first the packets
/// waiting now: at most as many as are queued as it is taken, so packets
/// still coming never hold it back. `false`: a write failed.
async fn write_said<W, Out>(
    frames: &mut FramedWrite<W, LengthDelimitedCodec>,
    saying: Saying<Out>,
    packets: &mut mpsc::Receiver<(DialId, Bytes)>,
) -> bool
where
    W: AsyncWrite + Unpin,
    Out: Serialize,
{
    let frame = match saying {
        Saying::Ahead(frame) => frame,
        Saying::InTurn(frame) => {
            for _ in 0..packets.len() {
                let Ok((dial, packet)) = packets.try_recv() else { break };
                if !write_wire(frames, Wire::<Out>::Packet { dial, packet }).await {
                    return false;
                }
            }
            frame
        }
    };
    write_wire(frames, Wire::Control(frame)).await
}

/// Write one frame. `false`: it failed.
async fn write_wire<W, Out>(frames: &mut FramedWrite<W, LengthDelimitedCodec>, wire: Wire<Out>) -> bool
where
    W: AsyncWrite + Unpin,
    Out: Serialize,
{
    let Ok(bytes) = postcard::to_stdvec(&wire) else { return false };
    frames.send(Bytes::from(bytes)).await.is_ok()
}
