//! Packet construction for local responses and the in-process Direct TCP stack.

use smoltcp::wire::{IpAddress, Ipv4Packet, Ipv6Packet, TcpPacket};

fn tcp_offset(packet: &[u8]) -> Option<usize> {
    match packet.first()? >> 4 {
        4 if packet.get(9) == Some(&6) && packet[0] & 0x0f >= 5 => {
            Some(usize::from(packet[0] & 0x0f) * 4)
        }
        6 if packet.len() >= 40 => {
            let mut next = packet[6];
            let mut offset = 40usize;
            for _ in 0..8 {
                match next {
                    6 => return Some(offset),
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
                    _ => return None,
                }
            }
            None
        }
        _ => None,
    }
}

pub(super) fn tcp_seq_flags(packet: &[u8]) -> Option<(u32, u8)> {
    let tcp = packet.get(tcp_offset(packet)?..)?;
    let seq = u32::from_be_bytes(tcp.get(4..8)?.try_into().ok()?);
    Some((seq, *tcp.get(13)?))
}

pub(super) fn seq_advance(flags: u8, payload_len: usize) -> u32 {
    let syn = u32::from((flags & 0x02) != 0);
    let fin = u32::from((flags & 0x01) != 0);
    u32::try_from(payload_len)
        .unwrap_or(u32::MAX)
        .wrapping_add(syn)
        .wrapping_add(fin)
}

/// Reset the sender, not the destination. Never answer a reset with a reset.
pub(super) fn tcp_rst(packet: &[u8], scratch: &mut [u8]) -> Option<usize> {
    let (seq, flags) = tcp_seq_flags(packet)?;
    if flags & 0x04 != 0 {
        return None;
    }
    let tcp = packet.get(tcp_offset(packet)?..)?;
    let data_off = usize::from(tcp[12] >> 4) * 4;
    if data_off < 20 || tcp.len() < data_off {
        return None;
    }
    let v6 = packet[0] >> 4 == 6;
    let ip_len = if v6 { 40 } else { 20 };
    let out = scratch.get_mut(..ip_len + 20)?;
    out.fill(0);
    if v6 {
        out[0] = 0x60;
        out[6] = 6;
        out[7] = 64;
        out[8..24].copy_from_slice(packet.get(24..40)?);
        out[24..40].copy_from_slice(packet.get(8..24)?);
    } else {
        out[0] = 0x45;
        out[8] = 64;
        out[9] = 6;
        out[12..16].copy_from_slice(packet.get(16..20)?);
        out[16..20].copy_from_slice(packet.get(12..16)?);
    }
    let reply = &mut out[ip_len..];
    reply[..2].copy_from_slice(&tcp[2..4]);
    reply[2..4].copy_from_slice(&tcp[..2]);
    reply[12] = 0x50;
    if flags & 0x10 != 0 {
        reply[4..8].copy_from_slice(&tcp[8..12]);
        reply[13] = 0x04;
    } else {
        let ack = seq.wrapping_add(seq_advance(flags, tcp.len() - data_off));
        reply[8..12].copy_from_slice(&ack.to_be_bytes());
        reply[13] = 0x14;
    }
    seal(out)?;
    Some(out.len())
}

/// Only for the local relay: it consumes one packet per offer and cannot
/// drain the tunnel's pending datagrams. Keep the initial sequence and TCP
/// options, the final PSH/FIN, and each byte of the checked stream exactly once.
pub(super) fn coalesce(first: &[u8], tls: &[u8], flags: u8, out: &mut [u8]) -> Option<usize> {
    let offset = tcp_offset(first)?;
    let header = offset + usize::from(*first.get(offset + 12)? >> 4) * 4;
    let out = out.get_mut(..header + tls.len())?;
    out[..header].copy_from_slice(first.get(..header)?);
    out[offset + 13] = (out[offset + 13] & !0x09) | (flags & 0x09);
    out[header..].copy_from_slice(tls);
    seal(out)?;
    Some(out.len())
}

fn seal(packet: &mut [u8]) -> Option<()> {
    let offset = tcp_offset(packet)?;
    let len = u16::try_from(packet.len()).ok()?;
    let (src, dst): (IpAddress, IpAddress) = if packet[0] >> 4 == 6 {
        let mut ip = Ipv6Packet::new_unchecked(&mut *packet);
        ip.set_payload_len(len.checked_sub(40)?);
        (ip.src_addr().into(), ip.dst_addr().into())
    } else {
        let mut ip = Ipv4Packet::new_unchecked(&mut *packet);
        ip.set_total_len(len);
        ip.fill_checksum();
        (ip.src_addr().into(), ip.dst_addr().into())
    };
    TcpPacket::new_checked(&mut packet[offset..])
        .ok()?
        .fill_checksum(&src, &dst);
    Some(())
}
