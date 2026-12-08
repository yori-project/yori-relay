//! What a connection by hand asks of a relay once it proved a key, a frame
//! at a time: to listen, to dial, to accept a dial that arrived, to hang
//! up and to leave; and the relay's answers, read as they come.

use super::ByHand;
use std::net::SocketAddr;
use yori_relay_protocol::frame::{DialId, DialRefused, FromRelay, ListenRefused, ToRelay};
use yori_relay_protocol::key::Key;

impl ByHand {
    /// Listen for its key, and the relay's answer.
    pub async fn listen(&mut self) -> Result<(), ListenRefused> {
        self.say(ToRelay::Listen);
        match self.said().await {
            Some(FromRelay::Listening) => Ok(()),
            Some(FromRelay::NotListening(why)) => Err(why),
            other => panic!("{other:?} where the answer to listening was expected"),
        }
    }

    /// Ask to dial `to`: the ask's number. The relay answers once the
    /// listener accepts it, or refuses it ([`ByHand::dialed`]).
    pub fn dial(&mut self, to: Key) -> u32 {
        let ask = self.asks;
        self.asks += 1;
        self.say(ToRelay::Dial { ask, to: *to.as_bytes() });
        ask
    }

    /// The relay's answer to the dial asked for last, which is what it says
    /// next.
    pub async fn dialed(&mut self) -> Result<DialId, DialRefused> {
        let asked = self.asks - 1;
        match self.said().await {
            Some(FromRelay::Dialed { ask, dial }) if ask == asked => Ok(dial),
            Some(FromRelay::NotDialed { ask, why }) if ask == asked => Err(why),
            other => panic!("{other:?} where the answer to dial {asked} was expected"),
        }
    }

    /// A dial arrives, which it accepts: the dial, and where the relay saw
    /// the dialer.
    pub async fn arrived(&mut self) -> (DialId, SocketAddr) {
        match self.said().await {
            Some(FromRelay::Arrived { dial, address }) => {
                self.say(ToRelay::Accept { dial });
                (dial, address)
            }
            other => panic!("{other:?} where a dial was expected to arrive"),
        }
    }

    /// The relay says a dial is over: which.
    pub async fn ended(&mut self) -> DialId {
        match self.said().await {
            Some(FromRelay::Ended { dial }) => dial,
            other => panic!("{other:?} where a dial was expected to end"),
        }
    }

    pub fn hang_up(&self, dial: DialId) {
        self.say(ToRelay::HangUp { dial });
    }

    /// Give its place up, and wait for the relay to hang up, past what it
    /// said before it heard.
    pub async fn leave(mut self) {
        self.say(ToRelay::Leaving);
        while self.said().await.is_some() {}
    }
}
