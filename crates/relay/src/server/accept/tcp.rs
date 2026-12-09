//! Taking TLS over TCP: the TLS
//! handshake, then the HTTPS request that asks to switch to the relay
//! protocol ([`crate::server::upgrade`]), answered `101` with the frames
//! straight after. The relay ends its own TLS, with nothing in front of
//! it: a proof of a key is bound to it. A connection is counted by the
//! address it comes from before its handshake starts. One turned away is
//! told why only as far as telling it is bounded: telling is a TLS
//! handshake, which the relay spends for no range beyond a few at once
//! and a few a second ([`crate::server::addresses`]), within its own rate,
//! and for nobody beyond `[relay] telling` at once, shared fairly between
//! ranges ([`telling`]); past them it is closed without a word.

use super::telling::{Hello, Telling};
use crate::server::admission::{Limit, TellingSlot};
use crate::server::identity::Shown;
use crate::server::range::Range;
use crate::server::serve::{Arriving, Handshaken, serve};
use crate::server::upgrade::{self, NotTaken};
use crate::server::{Shared, canonical};
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinSet;
use tokio_rustls::LazyConfigAcceptor;
use tokio_rustls::server::TlsStream;
use yori_relay_protocol::link;
use yori_relay_protocol::major::Major;
use yori_relay_protocol::proof::Exported;
use yori_relay_protocol::proof::{EXPORT_LABEL, EXPORTED};
use yori_relay_protocol::upgrade::answer::switching;
use yori_relay_protocol::upgrade::head::{Head, NoHead, read_head};

/// How long accepting TCP connections rests after the OS refuses one (it
/// is out of something), so the relay doesn't spin on it.
const ACCEPT_AGAIN_AFTER: Duration = Duration::from_millis(100);

/// Take TCP connections for as long as the relay runs. The connections'
/// tasks end with this one.
pub(in crate::server) async fn tcp(listener: TcpListener, shared: Arc<Shared>) {
    let (mut serving, mut telling) = (JoinSet::new(), Telling::default());
    loop {
        tokio::select! {
            accepted = listener.accept() => match accepted {
                Ok((stream, address)) => take(&shared, &mut serving, &mut telling, stream, canonical(address)),
                Err(_) => {
                    shared.counted.refused();
                    tokio::time::sleep(ACCEPT_AGAIN_AFTER).await;
                }
            },
            Some(_) = serving.join_next() => {}
            () = telling.changed() => {}
        }
    }
}

/// Take the connection `stream` from `address`, or turn it away: telling
/// it why only if the refusals told have room for it, as the relay
/// decides under the same lock as its arrival, and closing it without a
/// word if not.
fn take(
    shared: &Arc<Shared>,
    serving: &mut JoinSet<()>,
    telling: &mut Telling,
    stream: TcpStream,
    address: SocketAddr,
) {
    let (range, now) = (Range::widest(address.ip()), Instant::now());
    let limits = *shared.limits.borrow();
    let room = telling.room_for(range, limits.relay.telling(), now);
    let arrived = match room {
        Some(room) => {
            shared.arrive_or_tell(address).map_err(|refused| refused.telling.map(|slot| (refused.limit, slot, room)))
        }
        None => shared.arrive(address).map_err(|_| None),
    };
    match arrived {
        Ok((arriving, ended)) => {
            serving.spawn(serve(shared.clone(), ended, handshake(shared.showing.now(), stream, arriving)));
        }
        Err(Some((limit, slot, room))) => {
            let shared = shared.clone();
            telling.tell(range, room, now, |hello| refuse(shared, stream, limit, slot, hello));
        }
        Err(None) => {}
    }
}

/// Tell a connection turned away at `limit` so, as a web server that is
/// busy does: its TLS, its request read, and `503`, saying why in the
/// relay's own header. A machine can then say what turned it away, where
/// a connection closed at once would look like a broken network. It says
/// through `hello` when its ClientHello came. Within the relay's
/// `refused_within`, or it is closed as it stands; its range's slot
/// among those being told, `_telling`, is held until then.
async fn refuse(shared: Arc<Shared>, stream: TcpStream, limit: Limit, _telling: TellingSlot, hello: Hello) {
    let shown = shared.showing.now();
    let refusing = async {
        let starting = LazyConfigAcceptor::new(rustls::server::Acceptor::default(), stream).await.ok()?;
        hello.came();
        let mut stream = starting.into_stream(shown.tcp.config().clone()).await.ok()?;
        read_head(&mut stream, upgrade::request_head).await.ok()?;
        stream.write_all(NotTaken::TurnedAway(limit.said()).answer().as_bytes()).await.ok()?;
        stream.shutdown().await.ok()
    };
    let _ = tokio::time::timeout(shared.timers.refused_within, refusing).await;
}

/// Finish the TLS handshake with what is `shown`, read the request and
/// answer it: the connection of `arriving`, switched to the relay
/// protocol, if it is taken.
async fn handshake(shown: Arc<Shown>, stream: TcpStream, arriving: Arriving) -> Option<(Arriving, Handshaken)> {
    // Each frame is a packet someone waits for: never held for the next.
    stream.set_nodelay(true).ok()?;
    // Its TLS offers HTTP/1.1's ALPN alone, so a machine that offered
    // another is refused in the handshake.
    let mut stream = shown.tcp.accept(stream).await.ok()?;
    let (major, after) = switch(&mut stream).await?;
    let exported = stream.get_ref().1.export_keying_material([0u8; EXPORTED], EXPORT_LABEL, None).ok()?;
    let (receive, send) = tokio::io::split(stream);
    let link = link::over(std::io::Cursor::new(after).chain(receive), send, None, major);
    Some((arriving, Handshaken { link, exported: Exported::new(exported), shown }))
}

/// Read the request and answer it: if it is taken, `101` naming the major
/// it is taken in, that major and what came after the request, the start
/// of the machine's frames.
async fn switch(stream: &mut TlsStream<TcpStream>) -> Option<(Major, Vec<u8>)> {
    let read = match read_head(stream, upgrade::request_head).await {
        Ok(Head { head, after }) => upgrade::read(&head).map(|major| (major, after)),
        Err(NoHead::Malformed | NoHead::TooLong) => Err(NotTaken::BadRequest),
        Err(NoHead::Ended(_)) => return None,
    };
    let (major, after) = match read {
        Ok(taken) => taken,
        Err(not) => {
            // Its last word, as a web server's; the connection goes anyway.
            let _ = stream.write_all(not.answer().as_bytes()).await;
            let _ = stream.shutdown().await;
            return None;
        }
    };
    stream.write_all(switching(major).as_bytes()).await.ok()?;
    Some((major, after))
}
