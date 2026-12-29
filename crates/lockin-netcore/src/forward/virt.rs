//! In-memory network device for smoltcp integration and IPv4 checksum calculation.

use std::collections::VecDeque;

use smoltcp::phy::{
    Checksum, ChecksumCapabilities, Device, DeviceCapabilities, Medium, RxToken, TxToken,
};
use smoltcp::time::Instant;

pub(crate) const DEFAULT_VIRT_MTU: usize = 1280;

pub(super) struct Virt {
    pub(super) rx: VecDeque<Vec<u8>>,
    pub(super) tx: VecDeque<Vec<u8>>,
    pub(super) mtu: usize,
}

impl Default for Virt {
    fn default() -> Self {
        Self::with_mtu(DEFAULT_VIRT_MTU)
    }
}

impl Virt {
    pub(super) fn with_mtu(mtu: usize) -> Self {
        Self {
            rx: VecDeque::new(),
            tx: VecDeque::new(),
            mtu: mtu.clamp(576, 65_535),
        }
    }
}

pub(super) struct InToken(Vec<u8>);

impl RxToken for InToken {
    fn consume<R, F>(self, f: F) -> R
    where
        F: FnOnce(&[u8]) -> R,
    {
        f(&self.0)
    }
}

pub(super) struct OutToken<'a>(pub(super) &'a mut VecDeque<Vec<u8>>);

impl TxToken for OutToken<'_> {
    fn consume<R, F>(self, len: usize, f: F) -> R
    where
        F: FnOnce(&mut [u8]) -> R,
    {
        let mut buf = vec![0; len];
        let result = f(&mut buf);
        self.0.push_back(buf);
        result
    }
}

impl Device for Virt {
    type RxToken<'a> = InToken;
    type TxToken<'a> = OutToken<'a>;

    fn receive(&mut self, _timestamp: Instant) -> Option<(Self::RxToken<'_>, Self::TxToken<'_>)> {
        let packet = self.rx.pop_front()?;
        Some((InToken(packet), OutToken(&mut self.tx)))
    }

    fn transmit(&mut self, _timestamp: Instant) -> Option<Self::TxToken<'_>> {
        Some(OutToken(&mut self.tx))
    }

    fn capabilities(&self) -> DeviceCapabilities {
        let mut caps = DeviceCapabilities::default();
        caps.medium = Medium::Ip;
        caps.max_transmission_unit = self.mtu;
        // Packets arriving from the local TUN already have kernel-generated checksums;
        // skipping RX verification avoids a full-packet software checksum pass while
        // keeping valid TX checksums for packets written back to the kernel TUN.
        let mut csum = ChecksumCapabilities::default();
        csum.ipv4 = Checksum::Tx;
        csum.tcp = Checksum::Tx;
        csum.udp = Checksum::Tx;
        csum.icmpv4 = Checksum::Tx;
        csum.icmpv6 = Checksum::Tx;
        caps.checksum = csum;
        caps
    }
}

pub(super) fn transport_header(packet: &[u8]) -> Option<usize> {
    match packet.first().copied().map(|byte| byte >> 4) {
        Some(4) => {
            if packet.len() < 24 {
                return None;
            }
            let header = usize::from(packet[0] & 0x0f) * 4;
            if header < 20 || packet.len() < header + 4 || (packet[9] != 6 && packet[9] != 17) {
                return None;
            }
            Some(header)
        }
        Some(6) => {
            if packet.len() < 44 || (packet[6] != 6 && packet[6] != 17) {
                return None;
            }
            Some(40)
        }
        _ => None,
    }
}

pub(super) fn transport_port(packet: &[u8], source: bool) -> Option<u16> {
    let header = transport_header(packet)?;
    let at = header + if source { 0 } else { 2 };
    Some(u16::from_be_bytes([packet[at], packet[at + 1]]))
}

/// Rewrites TCP/UDP source or destination port and updates the transport
/// checksum incrementally in O(1) (RFC 1624) instead of scanning the full payload.
/// Falls back to full [`seal`] if the transport checksum field is zero on IPv4 UDP.
pub(super) fn rewrite_transport_port(packet: &mut [u8], source: bool, new_port: u16) {
    let Some(header) = transport_header(packet) else {
        return;
    };
    let at = header + if source { 0 } else { 2 };
    let old_port = u16::from_be_bytes([packet[at], packet[at + 1]]);
    if old_port == new_port {
        return;
    }
    packet[at..at + 2].copy_from_slice(&new_port.to_be_bytes());
    let version = packet[0] >> 4;
    let proto = if version == 4 { packet[9] } else { packet[6] };
    let sum_at = header + if proto == 6 { 16 } else { 6 };
    if packet.len() < sum_at + 2 {
        return;
    }
    let old_sum = u16::from_be_bytes([packet[sum_at], packet[sum_at + 1]]);
    // IPv4 UDP checksum 0 means "no checksum"; leave it as 0 rather than fabricating one.
    if version == 4 && proto == 17 && old_sum == 0 {
        return;
    }
    let mut updated = rfc1624_update_u16(old_sum, old_port, new_port);
    if proto == 17 && updated == 0 {
        updated = 0xffff;
    }
    packet[sum_at..sum_at + 2].copy_from_slice(&updated.to_be_bytes());
}

/// RFC 1624 Eq. 3 incremental 16-bit one's-complement checksum update.
#[inline]
fn rfc1624_update_u16(old_sum: u16, old_val: u16, new_val: u16) -> u16 {
    let mut sum = u32::from(!old_sum) + u32::from(!old_val) + u32::from(new_val);
    sum = (sum & 0xffff) + (sum >> 16);
    sum = (sum & 0xffff) + (sum >> 16);
    !u16::try_from(sum & 0xffff).unwrap_or(0)
}

pub(super) fn seal(packet: &mut [u8]) {
    match packet.first().copied().map(|byte| byte >> 4) {
        Some(4) => seal_v4(packet),
        Some(6) => seal_v6(packet),
        _ => {}
    }
}

pub(super) fn seal_v4(packet: &mut [u8]) {
    if packet.first().is_none_or(|byte| byte >> 4 != 4) || packet.len() < 20 {
        return;
    }
    let header = usize::from(packet[0] & 0x0f) * 4;
    if header < 20 || packet.len() < header {
        return;
    }
    packet[10] = 0;
    packet[11] = 0;
    let ip_sum = internet_checksum(&packet[..header], 0);
    packet[10..12].copy_from_slice(&ip_sum.to_be_bytes());
    let proto = packet[9];
    if proto != 6 && proto != 17 {
        return;
    }
    let src = u32::from_be_bytes([packet[12], packet[13], packet[14], packet[15]]);
    let dst = u32::from_be_bytes([packet[16], packet[17], packet[18], packet[19]]);
    let segment = &mut packet[header..];
    let sum_at = if proto == 6 { 16 } else { 6 };
    if segment.len() < sum_at + 2 {
        return;
    }
    segment[sum_at] = 0;
    segment[sum_at + 1] = 0;
    let mut acc = (src >> 16) + (src & 0xffff) + (dst >> 16) + (dst & 0xffff);
    acc += u32::from(proto);
    acc += u32::try_from(segment.len()).unwrap_or(0);
    let sum = internet_checksum(segment, acc);
    segment[sum_at..sum_at + 2].copy_from_slice(&sum.to_be_bytes());
}

pub(super) fn seal_v6(packet: &mut [u8]) {
    if packet.first().is_none_or(|byte| byte >> 4 != 6) || packet.len() < 48 {
        return;
    }
    let next = packet[6];
    if next != 6 && next != 17 {
        return;
    }
    let payload_len = usize::from(u16::from_be_bytes([packet[4], packet[5]]));
    if payload_len < 8 || packet.len() < 40 + payload_len {
        return;
    }
    let sum_at = 40 + if next == 6 { 16 } else { 6 };
    if packet.len() < sum_at + 2 {
        return;
    }
    packet[sum_at] = 0;
    packet[sum_at + 1] = 0;
    let mut acc = 0_u32;
    let mut index = 8;
    while index + 1 < 40 {
        acc += u32::from(u16::from_be_bytes([packet[index], packet[index + 1]]));
        index += 2;
    }
    let length = u32::try_from(payload_len).unwrap_or(0);
    acc += length >> 16;
    acc += length & 0xffff;
    acc += u32::from(next);
    let segment = &packet[40..40 + payload_len];
    let mut sum = internet_checksum(segment, acc);
    if next == 17 && sum == 0 {
        sum = 0xffff;
    }
    packet[sum_at..sum_at + 2].copy_from_slice(&sum.to_be_bytes());
}

pub(super) fn internet_checksum(data: &[u8], initial: u32) -> u16 {
    let mut sum = initial;
    let mut index = 0;
    while index + 1 < data.len() {
        sum += u32::from(u16::from_be_bytes([data[index], data[index + 1]]));
        index += 2;
    }
    if index < data.len() {
        sum += u32::from(data[index]) << 8;
    }
    while sum > 0xffff {
        sum = (sum & 0xffff) + (sum >> 16);
    }
    !u16::try_from(sum & 0xffff).unwrap_or(0)
}

#[cfg(test)]
fn set_transport_port(packet: &mut [u8], source: bool, port: u16) {
    let Some(header) = transport_header(packet) else {
        return;
    };
    let at = header + if source { 0 } else { 2 };
    packet[at..at + 2].copy_from_slice(&port.to_be_bytes());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn incremental_port_rewrite_matches_full_checksum_for_v4_and_v6() {
        let mut v4_inc = vec![0_u8; 44];
        v4_inc[0] = 0x45;
        v4_inc[2..4].copy_from_slice(&44_u16.to_be_bytes());
        v4_inc[8] = 64;
        v4_inc[9] = 6;
        v4_inc[12..16].copy_from_slice(&[10, 7, 0, 2]);
        v4_inc[16..20].copy_from_slice(&[93, 184, 216, 34]);
        v4_inc[20..22].copy_from_slice(&51234_u16.to_be_bytes());
        v4_inc[22..24].copy_from_slice(&443_u16.to_be_bytes());
        v4_inc[32] = 0x50;
        v4_inc[40..44].copy_from_slice(b"test");
        seal(&mut v4_inc);

        let mut v4_full = v4_inc.clone();
        rewrite_transport_port(&mut v4_inc, false, 7);
        set_transport_port(&mut v4_full, false, 7);
        seal(&mut v4_full);
        assert_eq!(v4_inc, v4_full);

        let mut v6_inc = vec![0_u8; 52];
        v6_inc[0] = 0x60;
        v6_inc[4..6].copy_from_slice(&12_u16.to_be_bytes());
        v6_inc[6] = 17;
        v6_inc[7] = 64;
        v6_inc[8..24].copy_from_slice(&[0xfd, 0, 1, 7, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 2]);
        v6_inc[24..40]
            .copy_from_slice(&[0x26, 6, 0x47, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x11, 0x11]);
        v6_inc[40..42].copy_from_slice(&55555_u16.to_be_bytes());
        v6_inc[42..44].copy_from_slice(&443_u16.to_be_bytes());
        v6_inc[44..46].copy_from_slice(&12_u16.to_be_bytes());
        v6_inc[48..52].copy_from_slice(b"quic");
        seal(&mut v6_inc);

        let mut v6_full = v6_inc.clone();
        rewrite_transport_port(&mut v6_inc, true, 12345);
        set_transport_port(&mut v6_full, true, 12345);
        seal(&mut v6_full);
        assert_eq!(v6_inc, v6_full);
    }
}
