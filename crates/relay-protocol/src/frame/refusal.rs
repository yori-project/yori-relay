//! Why a relay refused what a machine asked: a proof, a listen or a dial, each
//! said as the machine's end tells it. A newer relay may give a reason this
//! release doesn't know: it is `Unknown`, and the connection goes on as the
//! refusal's kind says. A relay never says `Unknown` itself.

/// Why a relay didn't take a proof.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// The signature isn't that key's over this connection's challenge,
    /// or names another relay.
    NotProved,
    /// The key already has as many connections as the relay allows it.
    TooManyConnections,
    /// The machine's address (an IPv6 address's /64) already has as many
    /// connections that proved a key as the relay allows it.
    TooManyFromAddress,
    /// No connection of that key with that secret is there to take over:
    /// it is gone, or another connection took it over first.
    NotTakenOver,
    /// A reason this release doesn't know, or none: so is the version
    /// refusal of the relays of 0.4.38, which no relay sends since.
    Unknown,
}

/// Why a connection may not listen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ListenRefused {
    /// Another connection listens for this key, and is still there.
    AlreadyListening,
    /// A reason this release doesn't know, or none.
    Unknown,
}

/// Why a dial wasn't made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DialRefused {
    /// No connection listens for that key at this relay.
    NobodyListening,
    /// This connection already has a dial to that key.
    AlreadyDialed,
    /// The key dials as many machines as the relay allows it at once.
    TooManyMachines,
    /// The connection has as many dials as one may, or makes them faster
    /// than one may.
    TooManyDials,
    /// The listener for that key has too many dials it hasn't accepted.
    ListenerBusy,
    /// The listener for that key didn't accept the dial in time.
    NoAnswer,
    /// A reason this release doesn't know, or none.
    Unknown,
}

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Refused::NotProved => f.write_str("it didn't take this machine's proof of its key"),
            Refused::TooManyConnections => f.write_str("this machine's key has as many connections there as it may"),
            Refused::TooManyFromAddress => {
                f.write_str("this machine's address has as many connections there as it may")
            }
            Refused::NotTakenOver => f.write_str("the connection this machine had there is gone"),
            Refused::Unknown => f.write_str("it refused this machine's proof for a reason this release doesn't know"),
        }
    }
}

impl std::fmt::Display for ListenRefused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ListenRefused::AlreadyListening => f.write_str("another connection already listens there for this key"),
            ListenRefused::Unknown => f.write_str("it refused to listen for a reason this release doesn't know"),
        }
    }
}

impl std::fmt::Display for DialRefused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            DialRefused::NobodyListening => "nobody listens there for that key",
            DialRefused::AlreadyDialed => "this connection already has a dial to that key",
            DialRefused::TooManyMachines => "this machine's key dials as many machines there as it may at once",
            DialRefused::TooManyDials => "this connection has as many dials as one may, or makes them too fast",
            DialRefused::ListenerBusy => "the machine with that key has too many dials waiting for it",
            DialRefused::NoAnswer => "the machine with that key didn't answer the dial",
            DialRefused::Unknown => "it refused the dial for a reason this release doesn't know",
        })
    }
}
