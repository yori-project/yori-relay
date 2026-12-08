//! Which limit turned a new connection away, and how the relay's answer
//! over TCP says it.

use yori_relay_protocol::upgrade::answer::TurnedAway;

/// Which limit turned a new connection away.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Limit {
    /// A range it is in started new connections faster than it may.
    TooFast,
    /// The relay had as many connections as it takes, and none it could
    /// end to make room: no unproved one, and no quiet place of a range
    /// over its fair share.
    Connections,
    /// The relay had as many unproved connections as it may, and none it
    /// could end to make room.
    RelayUnproved,
    /// The relay was nearly full, and a range it is in held its fair
    /// share.
    Share,
    /// A range it is in had as many unproved connections as it may.
    Unproved,
    /// The relay had no room to remember a range it is in.
    Unremembered,
    /// The relay's own rate had no room for it, or ran low and a range it
    /// is in drew more than its share lately.
    RelayTooFast,
}

impl Limit {
    /// How the relay's answer says it ([`TurnedAway`]): a range too fast,
    /// or holding its share, as they are; anything else of the relay's is
    /// the relay being busy.
    pub fn said(self) -> TurnedAway {
        match self {
            Limit::TooFast => TurnedAway::TooFast,
            Limit::Share => TurnedAway::NearlyFull,
            Limit::Connections | Limit::RelayUnproved | Limit::Unproved | Limit::Unremembered | Limit::RelayTooFast => {
                TurnedAway::Busy
            }
        }
    }
}
