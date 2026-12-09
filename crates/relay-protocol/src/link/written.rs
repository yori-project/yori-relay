//! Tests only: what a link's writer puts on the stream and what its reader
//! takes from bytes, each frame whole, its length first.

use super::{Link, Received, Sender, over};
use crate::frame::Coded;
use crate::major::Major;
use tokio::io::AsyncReadExt as _;

/// The one frame a link of `major` writes when `say` says it.
pub(crate) async fn written<Out: Coded + Send + 'static>(major: Major, say: impl FnOnce(&Sender<Out>)) -> Vec<u8> {
    let (ours, mut theirs) = tokio::io::duplex(1 << 16);
    let (read, write) = tokio::io::split(ours);
    let link: Link<Out, Out> = over(read, write, None, major);
    say(&link.sender);
    let mut length = [0u8; 4];
    theirs.read_exact(&mut length).await.unwrap();
    let mut body = vec![0u8; u32::from_be_bytes(length) as usize];
    theirs.read_exact(&mut body).await.unwrap();
    [&length[..], &body].concat()
}

/// What a link of `major` reads first from `bytes`.
pub(crate) async fn read<In: Coded + Send + 'static>(major: Major, bytes: Vec<u8>) -> Received<In> {
    let (sink, _) = tokio::io::duplex(64);
    let mut link: Link<In, In> = over(std::io::Cursor::new(bytes), sink, None, major);
    link.receiver.next().await.unwrap()
}
