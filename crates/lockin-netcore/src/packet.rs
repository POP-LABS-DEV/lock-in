use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use lockin_proto::network::v1::Transport;

use crate::error::{Error, Result};

pub(crate) struct View<'a> {
    pub dest: IpAddr,
    pub transport: Transport,
    pub src_port: u16,
    pub dst_port: u16,
    pub tcp_flags: u8,
    pub payload: &'a [u8],
    pub header_len: usize,
}

pub(crate) fn parse(packet: &[u8]) -> Option<View<'_>> {
    match packet.first()? >> 4 {
        4 => parse_v4(packet),
        6 => parse_v6(packet),
        _ => None,
    }
}

fn parse_v4(packet: &[u8]) -> Option<View<'_>> {
    if packet.len() < 20 {
        return None;
    }
    let header = usize::from(packet[0] & 0x0f) * 4;
    if header < 20 || packet.len() < header {
        return None;
    }
    let frag = u16::from_be_bytes([packet[6], packet[7]]);
    if frag & 0x1fff != 0 {
        return None;
    }
    let dest = IpAddr::V4(Ipv4Addr::new(
        packet[16], packet[17], packet[18], packet[19],
    ));
    transport(packet, header, packet[9], dest)
}

fn parse_v6(packet: &[u8]) -> Option<View<'_>> {
    if packet.len() < 40 {
        return None;
    }
    let mut dest_bytes = [0u8; 16];
    dest_bytes.copy_from_slice(&packet[24..40]);
    let dest = IpAddr::V6(Ipv6Addr::from(dest_bytes));
    let mut next = packet[6];
    let mut offset = 40usize;
    for _ in 0..8 {
        match next {
            0 | 43 | 60 => {
                let hdr = packet.get(offset..)?;
                if hdr.len() < 2 {
                    return None;
                }
                next = hdr[0];
                let len = usize::from(hdr[1]).checked_add(1)?.checked_mul(8)?;
                offset = offset.checked_add(len)?;
                if offset > packet.len() {
                    return None;
                }
            }
            44 => {
                let end = offset.checked_add(8)?;
                let hdr = packet.get(offset..end)?;
                next = hdr[0];
                let frag = u16::from_be_bytes([hdr[2], hdr[3]]);
                if frag & 0xfff8 != 0 {
                    return None;
                }
                offset = end;
            }
            // TCP (6), UDP (17), ICMPv6 (58), and any other upper-layer protocol.
            _ => return transport(packet, offset, next, dest),
        }
    }
    None
}

fn transport(packet: &[u8], header: usize, protocol: u8, dest: IpAddr) -> Option<View<'_>> {
    let rest = packet.get(header..)?;
    match protocol {
        6 if rest.len() >= 20 => {
            let data = usize::from(rest[12] >> 4) * 4;
            if data < 20 || rest.len() < data {
                return None;
            }
            Some(View {
                dest,
                transport: Transport::Tcp,
                src_port: u16::from_be_bytes([rest[0], rest[1]]),
                dst_port: u16::from_be_bytes([rest[2], rest[3]]),
                tcp_flags: rest[13],
                payload: &rest[data..],
                header_len: header,
            })
        }
        17 if rest.len() >= 8 => Some(View {
            dest,
            transport: Transport::Udp,
            src_port: u16::from_be_bytes([rest[0], rest[1]]),
            dst_port: u16::from_be_bytes([rest[2], rest[3]]),
            tcp_flags: 0,
            payload: &rest[8..],
            header_len: header,
        }),
        _ => Some(View {
            dest,
            transport: Transport::Unspecified,
            src_port: 0,
            dst_port: 0,
            tcp_flags: 0,
            payload: &[],
            header_len: header,
        }),
    }
}

/// Replaces a UDP payload in place and keeps the packet's direction.
///
/// A payload that is not shorter than the one already in `packet` leaves the
/// bytes alone. IP length and the UDP checksum are rewritten when it shrinks.
pub(crate) fn splice_udp_payload(packet: &mut [u8], payload: &[u8]) -> Result<usize> {
    let view = parse(packet).ok_or(Error::BadPacket)?;
    if view.transport != Transport::Udp || payload.len() >= view.payload.len() {
        return Ok(packet.len());
    }
    match view.dest {
        IpAddr::V4(_) => splice_v4(packet, view.src_port, view.dst_port, payload),
        IpAddr::V6(_) => splice_v6(packet, view.src_port, view.dst_port, payload),
    }
}

fn splice_v4(packet: &mut [u8], src_port: u16, dst_port: u16, payload: &[u8]) -> Result<usize> {
    if packet.len() < 20 {
        return Err(Error::BadPacket);
    }
    let header = usize::from(packet[0] & 0x0f) * 4;
    let total = header + 8 + payload.len();
    if header < 20 || packet.len() < total {
        return Err(Error::ShortBuffer);
    }
    packet[2..4].copy_from_slice(
        &u16::try_from(total)
            .map_err(|_| Error::BadPacket)?
            .to_be_bytes(),
    );
    packet[10] = 0;
    packet[11] = 0;
    let sum = ip_checksum(&packet[..header]);
    packet[10..12].copy_from_slice(&sum.to_be_bytes());
    write_udp_at(packet, header, src_port, dst_port, payload)?;
    udp_checksum_v4(packet, header, payload.len())
}

fn splice_v6(packet: &mut [u8], src_port: u16, dst_port: u16, payload: &[u8]) -> Result<usize> {
    let view = parse(packet).ok_or(Error::BadPacket)?;
    let udp_at = view.header_len;
    let udp_len = 8 + payload.len();
    let total = udp_at.checked_add(udp_len).ok_or(Error::BadPacket)?;
    if packet.len() < total {
        return Err(Error::ShortBuffer);
    }
    let new_plen = u16::try_from(total.saturating_sub(40)).map_err(|_| Error::BadPacket)?;
    packet[4..6].copy_from_slice(&new_plen.to_be_bytes());
    write_udp_at(packet, udp_at, src_port, dst_port, payload)?;
    udp_checksum_v6(packet, udp_at, payload.len())
}

pub(crate) fn write_udp_reply(request: &[u8], payload: &[u8], scratch: &mut [u8]) -> Result<usize> {
    let view = parse(request).ok_or(Error::BadPacket)?;
    match view.dest {
        IpAddr::V4(_) => write_v4_udp(request, &view, payload, scratch),
        IpAddr::V6(_) => write_v6_udp(request, &view, payload, scratch),
    }
}

fn write_v4_udp(
    request: &[u8],
    view: &View<'_>,
    payload: &[u8],
    scratch: &mut [u8],
) -> Result<usize> {
    let total = 20 + 8 + payload.len();
    if request.len() < 20 || scratch.len() < total {
        return Err(Error::ShortBuffer);
    }
    scratch[..20].copy_from_slice(&request[..20]);
    scratch[0] = 0x45;
    scratch[2..4].copy_from_slice(
        &u16::try_from(total)
            .map_err(|_| Error::BadPacket)?
            .to_be_bytes(),
    );
    scratch[10] = 0;
    scratch[11] = 0;
    scratch.copy_within(12..16, 16);
    scratch[12..16].copy_from_slice(&request[16..20]);
    let sum = ip_checksum(&scratch[..20]);
    scratch[10..12].copy_from_slice(&sum.to_be_bytes());
    write_udp_at(scratch, 20, view.dst_port, view.src_port, payload)?;
    udp_checksum_v4(scratch, 20, payload.len())
}

fn write_v6_udp(
    request: &[u8],
    view: &View<'_>,
    payload: &[u8],
    scratch: &mut [u8],
) -> Result<usize> {
    let total = 40 + 8 + payload.len();
    if request.len() < 40 || scratch.len() < total {
        return Err(Error::ShortBuffer);
    }
    scratch[..40].copy_from_slice(&request[..40]);
    let payload_len = u16::try_from(8 + payload.len()).map_err(|_| Error::BadPacket)?;
    scratch[4..6].copy_from_slice(&payload_len.to_be_bytes());
    scratch[6] = 17;
    scratch.copy_within(8..24, 24);
    scratch[8..24].copy_from_slice(&request[24..40]);
    write_udp_at(scratch, 40, view.dst_port, view.src_port, payload)?;
    udp_checksum_v6(scratch, 40, payload.len())
}

fn write_udp_at(
    scratch: &mut [u8],
    at: usize,
    src_port: u16,
    dst_port: u16,
    payload: &[u8],
) -> Result<()> {
    let udp_len = 8 + payload.len();
    let udp = scratch
        .get_mut(at..at + udp_len)
        .ok_or(Error::ShortBuffer)?;
    udp[0..2].copy_from_slice(&src_port.to_be_bytes());
    udp[2..4].copy_from_slice(&dst_port.to_be_bytes());
    udp[4..6].copy_from_slice(
        &u16::try_from(udp_len)
            .map_err(|_| Error::BadPacket)?
            .to_be_bytes(),
    );
    udp[6] = 0;
    udp[7] = 0;
    udp[8..].copy_from_slice(payload);
    Ok(())
}

fn udp_checksum_v4(scratch: &mut [u8], udp_at: usize, payload_len: usize) -> Result<usize> {
    let udp_len = 8 + payload_len;
    let mut sum = 0_u32;
    sum += u32::from(u16::from_be_bytes([scratch[12], scratch[13]]));
    sum += u32::from(u16::from_be_bytes([scratch[14], scratch[15]]));
    sum += u32::from(u16::from_be_bytes([scratch[16], scratch[17]]));
    sum += u32::from(u16::from_be_bytes([scratch[18], scratch[19]]));
    sum += 17;
    sum += u32::try_from(udp_len).map_err(|_| Error::BadPacket)?;
    fold_udp(scratch, udp_at, udp_len, sum)?;
    Ok(udp_at + udp_len)
}

fn udp_checksum_v6(scratch: &mut [u8], udp_at: usize, payload_len: usize) -> Result<usize> {
    let udp_len = 8 + payload_len;
    let mut sum = 0_u32;
    for index in (8..40).step_by(2) {
        sum += u32::from(u16::from_be_bytes([scratch[index], scratch[index + 1]]));
    }
    sum += u32::try_from(udp_len).map_err(|_| Error::BadPacket)?;
    sum += 17;
    fold_udp(scratch, udp_at, udp_len, sum)?;
    udp_at.checked_add(udp_len).ok_or(Error::BadPacket)
}

fn fold_udp(scratch: &mut [u8], udp_at: usize, udp_len: usize, mut sum: u32) -> Result<()> {
    let udp = scratch
        .get(udp_at..udp_at + udp_len)
        .ok_or(Error::ShortBuffer)?;
    let mut index = 0;
    while index + 1 < udp.len() {
        sum += u32::from(u16::from_be_bytes([udp[index], udp[index + 1]]));
        index += 2;
    }
    if index < udp.len() {
        sum += u32::from(udp[index]) << 8;
    }
    while sum > 0xffff {
        sum = (sum & 0xffff) + (sum >> 16);
    }
    let mut checksum = !u16::try_from(sum & 0xffff).unwrap_or(0);
    if checksum == 0 {
        checksum = 0xffff;
    }
    scratch[udp_at + 6..udp_at + 8].copy_from_slice(&checksum.to_be_bytes());
    Ok(())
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

/// `ICMPv6` Packet Too Big (type 2) aimed back at the sender.
///
/// The copy of the original packet stops at the IPv6 minimum MTU (1280).
///
/// # Errors
///
/// [`Error::BadPacket`] when `original` is not an IPv6 packet.
/// [`Error::ShortBuffer`] when `scratch` cannot hold the reply.
pub(crate) fn icmpv6_packet_too_big(
    original: &[u8],
    mtu: u16,
    scratch: &mut [u8],
) -> Result<usize> {
    if original.len() < 40 || original[0] >> 4 != 6 {
        return Err(Error::BadPacket);
    }
    let copied = original.len().min(1232);
    let total = 48 + copied;
    if scratch.len() < total {
        return Err(Error::ShortBuffer);
    }
    scratch[..total].fill(0);
    scratch[0] = 0x60;
    let icmp_len = u16::try_from(8 + copied).map_err(|_| Error::BadPacket)?;
    scratch[4..6].copy_from_slice(&icmp_len.to_be_bytes());
    scratch[6] = 58;
    scratch[7] = 64;
    scratch[8..24].copy_from_slice(&original[24..40]);
    scratch[24..40].copy_from_slice(&original[8..24]);
    scratch[40] = 2;
    scratch[44..48].copy_from_slice(&u32::from(mtu).to_be_bytes());
    scratch[48..total].copy_from_slice(&original[..copied]);
    icmpv6_checksum(scratch, total)?;
    Ok(total)
}

fn icmpv6_checksum(packet: &mut [u8], total: usize) -> Result<()> {
    let icmp_len = total - 40;
    packet[42] = 0;
    packet[43] = 0;
    let mut sum = 0_u32;
    for index in (8..40).step_by(2) {
        sum += u32::from(u16::from_be_bytes([packet[index], packet[index + 1]]));
    }
    sum += u32::try_from(icmp_len).map_err(|_| Error::BadPacket)?;
    sum += 58;
    let icmp = &packet[40..total];
    let mut index = 0;
    while index + 1 < icmp.len() {
        sum += u32::from(u16::from_be_bytes([icmp[index], icmp[index + 1]]));
        index += 2;
    }
    if index < icmp.len() {
        sum += u32::from(icmp[index]) << 8;
    }
    while sum > 0xffff {
        sum = (sum & 0xffff) + (sum >> 16);
    }
    let checksum = !u16::try_from(sum & 0xffff).unwrap_or(0);
    packet[42..44].copy_from_slice(&checksum.to_be_bytes());
    Ok(())
}

pub(crate) fn ip_bytes(ip: IpAddr, out: &mut [u8; 16]) -> usize {
    match ip {
        IpAddr::V4(addr) => {
            out[..4].copy_from_slice(&addr.octets());
            4
        }
        IpAddr::V6(addr) => {
            out.copy_from_slice(&addr.octets());
            16
        }
    }
}
