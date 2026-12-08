//! The connection ids of every connection between a machine and a relay,
//! at both ends: random, and never
//! retired. A machine keeps each of its connections to its relay to the
//! local address it was heard on by the ids that connection's handshake
//! named: an id either end retired and
//! replaced would leave it ids it can't place. Quinn retires a
//! connection's ids only for a generator that gives them a lifetime, and
//! this one gives none.
/// How many bytes each id is.
pub const SIZE: usize = 8;

/// Makes the ids of a connection between a machine and a relay: the
/// machine's endpoint's, and the relay's.
pub struct ConnectionIds;

impl quinn::ConnectionIdGenerator for ConnectionIds {
    fn generate_cid(&mut self) -> quinn::ConnectionId {
        let mut id = [0u8; SIZE];
        getrandom::fill(&mut id).expect("the system's random numbers");
        quinn::ConnectionId::new(&id)
    }

    fn cid_len(&self) -> usize {
        SIZE
    }

    fn cid_lifetime(&self) -> Option<std::time::Duration> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use quinn::ConnectionIdGenerator as _;

    #[test]
    fn the_ids_of_a_connection_to_a_relay_are_never_retired() {
        let mut ids = ConnectionIds;
        assert_eq!(ids.cid_lifetime(), None);
        assert_ne!(ids.generate_cid(), ids.generate_cid());
        assert_eq!(ids.generate_cid().len(), ids.cid_len());
    }
}
