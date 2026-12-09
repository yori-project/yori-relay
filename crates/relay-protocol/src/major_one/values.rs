//! The values inside major 1's frames, each way: a value read is checked as
//! it becomes this crate's own (`None`: missing, or out of range, which
//! makes its frame no frame).

use super::m1;
use crate::proof::KnownAs;
use crate::take_over::{Claim, Place, Proof};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

/// 32 bytes, as a key, a nonce, a secret, a pin or a place's name is.
pub(super) fn bytes32(bytes: Vec<u8>) -> Option<[u8; 32]> {
    bytes.try_into().ok()
}

/// An address: its IP as 4 or 16 bytes, and its port.
pub(super) fn address(address: SocketAddr) -> m1::Address {
    let ip = match address.ip() {
        IpAddr::V4(ip) => ip.octets().to_vec(),
        IpAddr::V6(ip) => ip.octets().to_vec(),
    };
    m1::Address { ip, port: u32::from(address.port()) }
}

/// The address read, when it is there, its IP 4 or 16 bytes and its port
/// within 16 bits.
pub(super) fn own_address(address: Option<m1::Address>) -> Option<SocketAddr> {
    let m1::Address { ip, port } = address?;
    let ip = match ip.len() {
        4 => IpAddr::V4(Ipv4Addr::from(<[u8; 4]>::try_from(ip).ok()?)),
        16 => IpAddr::V6(Ipv6Addr::from(<[u8; 16]>::try_from(ip).ok()?)),
        _ => return None,
    };
    Some(SocketAddr::new(ip, u16::try_from(port).ok()?))
}

pub(super) fn known_as(relay: KnownAs) -> m1::KnownAs {
    let known = match relay {
        KnownAs::Name(name) => m1::known_as::KnownAs::Name(name),
        KnownAs::Pin(pin) => m1::known_as::KnownAs::Pin(pin.to_vec()),
    };
    m1::KnownAs { known_as: Some(known) }
}

/// How the proof names the relay, when it says.
pub(super) fn own_known_as(relay: Option<m1::KnownAs>) -> Option<KnownAs> {
    Some(match relay?.known_as? {
        m1::known_as::KnownAs::Name(name) => KnownAs::Name(name),
        m1::known_as::KnownAs::Pin(pin) => KnownAs::Pin(bytes32(pin)?),
    })
}

pub(super) fn claim(claim: Claim) -> m1::Claim {
    m1::Claim { place: claim.place.0.to_vec(), proof: claim.proof.0.to_vec(), number: claim.number }
}

pub(super) fn own_claim(claim: m1::Claim) -> Option<Claim> {
    Some(Claim { place: Place(bytes32(claim.place)?), proof: Proof(bytes32(claim.proof)?), number: claim.number })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_is_read_only_with_an_ip_of_either_size_and_a_port_within_16_bits() {
        for address in ["192.0.2.7:65535", "[2001:db8::7]:1", "[::ffff:192.0.2.7]:9"] {
            let address: SocketAddr = address.parse().unwrap();
            assert_eq!(own_address(Some(super::address(address))), Some(address));
        }
        let wrong = |ip: Vec<u8>, port| own_address(Some(m1::Address { ip, port }));
        assert_eq!(wrong(vec![1; 5], 9), None);
        assert_eq!(wrong(Vec::new(), 9), None);
        assert_eq!(wrong(vec![1; 4], 65_536), None);
        assert_eq!(own_address(None), None, "missing");
    }
}
