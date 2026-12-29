use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};

use crate::error::{Error, Result};
use crate::live::{LiveTunnel, Seal};

pub(crate) fn seal(
    hops: &mut [LiveTunnel],
    packet: &[u8],
    now_unix_ms: i64,
    scratch: &mut [u8],
    side: &mut Vec<u8>,
) -> Result<Seal> {
    let Some(last) = hops.len().checked_sub(1) else {
        return Err(Error::NoEndpoint);
    };
    if last == 0 {
        return hops[0].encapsulate(packet, now_unix_ms, scratch);
    }
    let mut sealed = hops[last].encapsulate(packet, now_unix_ms, scratch)?;
    for index in (0..last).rev() {
        let Seal::Data { len, endpoint } = sealed else {
            return Ok(Seal::NotReady);
        };
        side.clear();
        side.extend_from_slice(scratch.get(..len).ok_or(Error::ShortBuffer)?);
        let wrapped = wrap_udp(endpoint, side)?;
        sealed = hops[index].encapsulate(&wrapped, now_unix_ms, scratch)?;
    }
    Ok(sealed)
}

pub(in crate::hop) fn wrap_udp(endpoint: SocketAddr, payload: &[u8]) -> Result<Vec<u8>> {
    match endpoint {
        SocketAddr::V4(addr) => wrap_v4(*addr.ip(), addr.port(), payload),
        SocketAddr::V6(addr) => wrap_v6(*addr.ip(), addr.port(), payload),
    }
}

pub(in crate::hop) fn unwrap_udp(packet: &[u8]) -> Result<(SocketAddr, Vec<u8>)> {
    let view = crate::packet::parse(packet).ok_or(Error::BadPacket)?;
    if view.transport != lockin_proto::network::v1::Transport::Udp {
        return Err(Error::BadPacket);
    }
    let endpoint = SocketAddr::new(view.dest, view.dst_port);
    Ok((endpoint, view.payload.to_vec()))
}

fn wrap_v4(dest: Ipv4Addr, port: u16, payload: &[u8]) -> Result<Vec<u8>> {
    let udp_len = 8usize.saturating_add(payload.len());
    let total = 20usize.saturating_add(udp_len);
    let total_u16 = u16::try_from(total).map_err(|_| Error::BadPacket)?;
    let udp_u16 = u16::try_from(udp_len).map_err(|_| Error::BadPacket)?;
    let mut packet = vec![0_u8; total];
    packet[0] = 0x45;
    packet[2..4].copy_from_slice(&total_u16.to_be_bytes());
    packet[8] = 64;
    packet[9] = 17;
    packet[12..16].copy_from_slice(&[10, 0, 0, 2]);
    packet[16..20].copy_from_slice(&dest.octets());
    let sum = ip_checksum(&packet[..20]);
    packet[10..12].copy_from_slice(&sum.to_be_bytes());
    write_udp(&mut packet, 20, port, udp_u16, payload);
    Ok(packet)
}

fn wrap_v6(dest: Ipv6Addr, port: u16, payload: &[u8]) -> Result<Vec<u8>> {
    let udp_len = 8usize.saturating_add(payload.len());
    let udp_u16 = u16::try_from(udp_len).map_err(|_| Error::BadPacket)?;
    let mut packet = vec![0_u8; 40usize.saturating_add(udp_len)];
    packet[0] = 0x60;
    packet[4..6].copy_from_slice(&udp_u16.to_be_bytes());
    packet[6] = 17;
    packet[7] = 64;
    packet[8..24].copy_from_slice(&Ipv6Addr::new(0x2001, 0x0db8, 0, 0, 0, 0, 0, 2).octets());
    packet[24..40].copy_from_slice(&dest.octets());
    write_udp(&mut packet, 40, port, udp_u16, payload);
    Ok(packet)
}

fn write_udp(packet: &mut [u8], at: usize, port: u16, udp_len: u16, payload: &[u8]) {
    packet[at..at + 2].copy_from_slice(&51820_u16.to_be_bytes());
    packet[at + 2..at + 4].copy_from_slice(&port.to_be_bytes());
    packet[at + 4..at + 6].copy_from_slice(&udp_len.to_be_bytes());
    packet[at + 8..at + 8 + payload.len()].copy_from_slice(payload);
}

/// IPv4 TCP segment whose payload is one guard handshake chunk.
pub(in crate::hop) fn tcp_segment(payload: &[u8]) -> Vec<u8> {
    let total = 40usize.saturating_add(payload.len());
    let mut packet = vec![0_u8; total];
    packet[0] = 0x45;
    let total_u16 = u16::try_from(total).unwrap_or(u16::MAX);
    packet[2..4].copy_from_slice(&total_u16.to_be_bytes());
    packet[8] = 64;
    packet[9] = 6;
    packet[12..16].copy_from_slice(&[10, 7, 0, 2]);
    packet[16..20].copy_from_slice(&[192, 0, 2, 1]);
    packet[20..22].copy_from_slice(&443_u16.to_be_bytes());
    packet[22..24].copy_from_slice(&443_u16.to_be_bytes());
    packet[32] = 0x50;
    packet[40..].copy_from_slice(payload);
    let sum = ip_checksum(&packet[..20]);
    packet[10..12].copy_from_slice(&sum.to_be_bytes());
    packet
}

pub(in crate::hop) fn tcp_payload(packet: &[u8]) -> Option<&[u8]> {
    let version = packet.first().copied().unwrap_or(0) >> 4;
    if version != 4 || packet.len() < 40 || packet[9] != 6 {
        return None;
    }
    let header = usize::from(packet[0] & 0x0f) * 4;
    let tcp = packet.get(header..)?;
    let data_at = usize::from(tcp.get(12).copied().unwrap_or(0) >> 4) * 4;
    if data_at < 20 {
        return None;
    }
    tcp.get(data_at..)
}

fn ip_checksum(header: &[u8]) -> u16 {
    let mut sum = 0_u32;
    let mut index = 0;
    while index + 1 < header.len() {
        sum += u32::from(u16::from_be_bytes([header[index], header[index + 1]]));
        index += 2;
    }
    while sum > 0xffff {
        sum = (sum & 0xffff) + (sum >> 16);
    }
    !u16::try_from(sum & 0xffff).unwrap_or(0)
}
