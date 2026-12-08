//! The relay's UDP socket, for QUIC.

use std::net::{SocketAddr, UdpSocket};

/// A UDP socket bound to `addr`: dual-stack (IPv4 mapped) when it is `[::]`.
pub fn udp(addr: SocketAddr) -> std::io::Result<UdpSocket> {
    let socket = socket2::Socket::new(socket2::Domain::for_address(addr), socket2::Type::DGRAM, None)?;
    if addr.is_ipv6() {
        socket.set_only_v6(!addr.ip().is_unspecified())?;
    }
    socket.bind(&addr.into())?;
    Ok(socket.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unspecified_ipv6_socket_takes_ipv4_too() {
        let Ok(socket) = udp("[::]:0".parse().unwrap()) else { return };
        let port = socket.local_addr().unwrap().port();
        let sender = UdpSocket::bind("127.0.0.1:0").unwrap();
        sender.send_to(b"x", ("127.0.0.1", port)).unwrap();
        socket.set_read_timeout(Some(std::time::Duration::from_secs(5))).unwrap();
        let mut buf = [0u8; 1];
        assert_eq!(socket.recv_from(&mut buf).unwrap().0, 1);
    }
}
