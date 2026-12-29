use std::net::IpAddr;

use crate::error::{Error, Result};

const A: u16 = 1;
const AAAA: u16 = 28;
const SVCB: u16 = 64;
const HTTPS: u16 = 65;
const ECH: u16 = 5;
const CLASS_IN: u16 = 1;

pub(crate) struct Question {
    name: [u8; 256],
    name_len: usize,
    pub qtype: u16,
    pub end: usize,
}

impl Question {
    pub(crate) fn name(&self) -> Option<&str> {
        std::str::from_utf8(&self.name[..self.name_len]).ok()
    }
}

pub(crate) enum LocalAnswer {
    Sink,
    NxDomain,
}

pub(crate) struct Written {
    pub kind: LocalAnswer,
    pub len: usize,
}

pub(crate) struct Learned {
    pub ip: IpAddr,
    pub name: String,
    pub ttl: u32,
}

pub(crate) fn question(msg: &[u8]) -> Option<Question> {
    if msg.len() < 12 || u16::from_be_bytes([msg[4], msg[5]]) != 1 {
        return None;
    }
    let mut name = [0u8; 256];
    let (wire_end, name_len) = read_name(msg, 12, &mut name)?;
    let tail = msg.get(wire_end..wire_end + 4)?;
    Some(Question {
        name,
        name_len,
        qtype: u16::from_be_bytes([tail[0], tail[1]]),
        end: wire_end + 4,
    })
}

pub(crate) fn write_local(
    query: &[u8],
    parsed: &Question,
    sink: Option<IpAddr>,
    ttl: u32,
    out: &mut [u8],
) -> Result<Written> {
    if parsed.end > query.len() || out.len() < parsed.end {
        return Err(Error::ShortBuffer);
    }
    out[..parsed.end].copy_from_slice(&query[..parsed.end]);
    let address = sink.and_then(|ip| record_for(parsed.qtype, ip));
    if sink.is_none() {
        finish_header(out, 0, 3);
        return Ok(Written {
            kind: LocalAnswer::NxDomain,
            len: parsed.end,
        });
    }
    let Some(address) = address else {
        finish_header(out, 0, 0);
        return Ok(Written {
            kind: LocalAnswer::Sink,
            len: parsed.end,
        });
    };
    let answer_at = parsed.end;
    let need = answer_at + 12 + address.len();
    if out.len() < need {
        return Err(Error::ShortBuffer);
    }
    out[answer_at] = 0xc0;
    out[answer_at + 1] = 0x0c;
    out[answer_at + 2..answer_at + 4].copy_from_slice(&parsed.qtype.to_be_bytes());
    out[answer_at + 4..answer_at + 6].copy_from_slice(&CLASS_IN.to_be_bytes());
    out[answer_at + 6..answer_at + 10].copy_from_slice(&ttl.to_be_bytes());
    let rdlen = u16::try_from(address.len()).map_err(|_| Error::BadDns)?;
    out[answer_at + 10..answer_at + 12].copy_from_slice(&rdlen.to_be_bytes());
    out[answer_at + 12..need].copy_from_slice(&address);
    finish_header(out, 1, 0);
    Ok(Written {
        kind: LocalAnswer::Sink,
        len: need,
    })
}

pub(crate) fn write_servfail(query: &[u8], parsed: &Question, out: &mut [u8]) -> Result<usize> {
    if parsed.end > query.len() || out.len() < parsed.end {
        return Err(Error::ShortBuffer);
    }
    out[..parsed.end].copy_from_slice(&query[..parsed.end]);
    finish_header(out, 0, 2);
    Ok(parsed.end)
}

pub(crate) fn rewrite(
    msg: &[u8],
    max_ttl: i32,
    strip_ech: bool,
    out: &mut [u8],
) -> Result<(usize, Vec<Learned>)> {
    if msg.len() < 12 || out.len() < 12 {
        return Err(Error::BadDns);
    }
    let counts = [
        u16::from_be_bytes([msg[4], msg[5]]),
        u16::from_be_bytes([msg[6], msg[7]]),
        u16::from_be_bytes([msg[8], msg[9]]),
        u16::from_be_bytes([msg[10], msg[11]]),
    ];
    out[..12].copy_from_slice(&msg[..12]);
    let mut src = 12;
    let mut dst = 12;
    let mut query_name: Option<String> = None;
    for index in 0..counts[0] {
        if index == 0 {
            query_name = owner_name(msg, src);
        }
        src = copy_name_and(msg, src, 4, out, &mut dst)?;
    }
    let mut learned = Vec::new();
    let records = usize::from(counts[1]) + usize::from(counts[2]) + usize::from(counts[3]);
    for _ in 0..records {
        src = rewrite_rr(
            msg,
            src,
            max_ttl,
            strip_ech,
            query_name.as_deref(),
            out,
            &mut dst,
            &mut learned,
        )?;
    }
    Ok((dst, learned))
}

#[allow(clippy::too_many_arguments)]
fn rewrite_rr(
    msg: &[u8],
    src: usize,
    max_ttl: i32,
    strip_ech: bool,
    query_name: Option<&str>,
    out: &mut [u8],
    dst: &mut usize,
    learned: &mut Vec<Learned>,
) -> Result<usize> {
    let name_end = skip_name(msg, src).ok_or(Error::BadDns)?;
    copy_range(msg, src, name_end, out, dst)?;
    let header = msg.get(name_end..name_end + 10).ok_or(Error::BadDns)?;
    let typ = u16::from_be_bytes([header[0], header[1]]);
    let class = u16::from_be_bytes([header[2], header[3]]);
    let ttl = cap_ttl(
        u32::from_be_bytes([header[4], header[5], header[6], header[7]]),
        max_ttl,
    );
    let rdlen = usize::from(u16::from_be_bytes([header[8], header[9]]));
    let rdata_off = name_end + 10;
    let rdata = msg.get(rdata_off..rdata_off + rdlen).ok_or(Error::BadDns)?;
    let replaced = if strip_ech && (typ == SVCB || typ == HTTPS) {
        Some(strip_ech_param(msg, rdata_off, rdlen).ok_or(Error::BadDns)?)
    } else {
        None
    };
    let body = replaced.as_deref().unwrap_or(rdata);
    let rdlen_out = u16::try_from(body.len()).map_err(|_| Error::BadDns)?;
    let start = *dst;
    let need = start + 10 + body.len();
    if out.len() < need {
        return Err(Error::ShortBuffer);
    }
    out[start..start + 2].copy_from_slice(&typ.to_be_bytes());
    out[start + 2..start + 4].copy_from_slice(&class.to_be_bytes());
    out[start + 4..start + 8].copy_from_slice(&ttl.to_be_bytes());
    out[start + 8..start + 10].copy_from_slice(&rdlen_out.to_be_bytes());
    out[start + 10..need].copy_from_slice(body);
    *dst = need;
    if let Some(ip) = address_of(typ, rdata)
        && let Some(name) = owner_name(msg, src)
    {
        record_learned(learned, ip, &name, query_name, ttl);
    } else if (typ == SVCB || typ == HTTPS)
        && let Some(name) = owner_name(msg, src)
    {
        for ip in svcb_ip_hints(msg, rdata_off, rdlen) {
            record_learned(learned, ip, &name, query_name, ttl);
        }
    }
    Ok(rdata_off + rdlen)
}

fn record_learned(
    learned: &mut Vec<Learned>,
    ip: IpAddr,
    name: &str,
    query_name: Option<&str>,
    ttl: u32,
) {
    learned.push(Learned {
        ip,
        name: name.to_owned(),
        ttl,
    });
    if let Some(qname) = query_name
        && !qname.eq_ignore_ascii_case(name)
    {
        learned.push(Learned {
            ip,
            name: qname.to_owned(),
            ttl,
        });
    }
}

fn svcb_ip_hints(msg: &[u8], rdata_off: usize, rdlen: usize) -> Vec<IpAddr> {
    const IPV4_HINT: u16 = 4;
    const IPV6_HINT: u16 = 6;
    let mut out = Vec::new();
    if rdlen < 3 {
        return out;
    }
    let Some(rdata) = msg.get(rdata_off..rdata_off + rdlen) else {
        return out;
    };
    let Some(target_end) = skip_name(msg, rdata_off + 2) else {
        return out;
    };
    if target_end < rdata_off + 2 || target_end > rdata_off + rdlen {
        return out;
    }
    let mut cursor = target_end - rdata_off;
    while cursor + 4 <= rdata.len() {
        let key = u16::from_be_bytes([rdata[cursor], rdata[cursor + 1]]);
        let len = usize::from(u16::from_be_bytes([rdata[cursor + 2], rdata[cursor + 3]]));
        let next = cursor + 4 + len;
        if next > rdata.len() {
            break;
        }
        let val = &rdata[cursor + 4..next];
        if key == IPV4_HINT && len % 4 == 0 {
            for &octets in val.as_chunks::<4>().0 {
                out.push(IpAddr::from(octets));
            }
        } else if key == IPV6_HINT && len % 16 == 0 {
            for &octets in val.as_chunks::<16>().0 {
                out.push(IpAddr::from(octets));
            }
        }
        cursor = next;
    }
    out
}

pub(crate) fn cap_ttl(ttl: u32, max_ttl: i32) -> u32 {
    match u32::try_from(max_ttl) {
        Ok(max) if max_ttl > 0 => ttl.min(max),
        _ => ttl,
    }
}

fn address_of(typ: u16, rdata: &[u8]) -> Option<IpAddr> {
    match typ {
        A if rdata.len() == 4 => {
            let mut octets = [0u8; 4];
            octets.copy_from_slice(rdata);
            Some(IpAddr::from(octets))
        }
        AAAA if rdata.len() == 16 => {
            let mut octets = [0u8; 16];
            octets.copy_from_slice(rdata);
            Some(IpAddr::from(octets))
        }
        _ => None,
    }
}

fn owner_name(msg: &[u8], offset: usize) -> Option<String> {
    let mut buf = [0u8; 256];
    let len = read_name(msg, offset, &mut buf)?.1;
    std::str::from_utf8(&buf[..len]).ok().map(str::to_owned)
}

fn record_for(qtype: u16, sink: IpAddr) -> Option<Vec<u8>> {
    match (qtype, sink) {
        (A, IpAddr::V4(addr)) => Some(addr.octets().to_vec()),
        (AAAA, IpAddr::V6(addr)) => Some(addr.octets().to_vec()),
        _ => None,
    }
}

fn finish_header(out: &mut [u8], ancount: u16, rcode: u8) {
    let flags = u16::from_be_bytes([out[2], out[3]]);
    let rd = flags & 0x0100;
    let next = 0x8480 | rd | u16::from(rcode);
    out[2..4].copy_from_slice(&next.to_be_bytes());
    out[6..8].copy_from_slice(&ancount.to_be_bytes());
    out[8] = 0;
    out[9] = 0;
    out[10] = 0;
    out[11] = 0;
}

fn copy_name_and(
    msg: &[u8],
    src: usize,
    extra: usize,
    out: &mut [u8],
    dst: &mut usize,
) -> Result<usize> {
    let name_end = skip_name(msg, src).ok_or(Error::BadDns)?;
    let stop = name_end + extra;
    copy_range(msg, src, stop, out, dst)?;
    Ok(stop)
}

fn copy_range(msg: &[u8], from: usize, to: usize, out: &mut [u8], dst: &mut usize) -> Result<()> {
    let bytes = msg.get(from..to).ok_or(Error::BadDns)?;
    let end = dst.saturating_add(bytes.len());
    if out.len() < end {
        return Err(Error::ShortBuffer);
    }
    out[*dst..end].copy_from_slice(bytes);
    *dst = end;
    Ok(())
}

fn strip_ech_param(msg: &[u8], rdata_off: usize, rdlen: usize) -> Option<Vec<u8>> {
    let rdata = msg.get(rdata_off..rdata_off + rdlen)?;
    let target_end = skip_name(msg, rdata_off + 2)?;
    if target_end < rdata_off + 2 || target_end > rdata_off + rdlen {
        return None;
    }
    let header_len = target_end - rdata_off;
    let mut kept = Vec::with_capacity(rdata.len());
    kept.extend_from_slice(&rdata[..header_len]);
    let mut cursor = header_len;
    while cursor + 4 <= rdata.len() {
        let key = u16::from_be_bytes([rdata[cursor], rdata[cursor + 1]]);
        let len = usize::from(u16::from_be_bytes([rdata[cursor + 2], rdata[cursor + 3]]));
        let next = cursor + 4 + len;
        if next > rdata.len() {
            return None;
        }
        if key != ECH {
            kept.extend_from_slice(&rdata[cursor..next]);
        }
        cursor = next;
    }
    (cursor == rdata.len()).then_some(kept)
}

fn skip_name(msg: &[u8], offset: usize) -> Option<usize> {
    let mut index = offset;
    for _ in 0..64 {
        let len = *msg.get(index)?;
        if len == 0 {
            return Some(index + 1);
        }
        if len & 0xc0 == 0xc0 {
            msg.get(index + 1)?;
            return Some(index + 2);
        }
        if len & 0xc0 != 0 {
            return None;
        }
        index += 1 + usize::from(len);
    }
    None
}

fn read_name(msg: &[u8], offset: usize, buf: &mut [u8; 256]) -> Option<(usize, usize)> {
    let wire_end = skip_name(msg, offset)?;
    let mut index = offset;
    let mut written = 0;
    let mut hops = 0_usize;
    let mut seen = [usize::MAX; 16];
    for _ in 0..64 {
        let marker = *msg.get(index)?;
        if marker == 0 {
            if written > 0 && buf.get(written - 1) == Some(&b'.') {
                written -= 1;
            }
            return Some((wire_end, written));
        }
        if marker & 0xc0 == 0xc0 {
            let next = *msg.get(index + 1)?;
            let ptr = usize::from(u16::from(marker & 0x3f) << 8 | u16::from(next));
            if ptr >= msg.len() || hops >= seen.len() || seen[..hops].contains(&ptr) {
                return None;
            }
            seen[hops] = ptr;
            hops += 1;
            index = ptr;
            continue;
        }
        if marker & 0xc0 != 0 {
            return None;
        }
        let len = usize::from(marker);
        if written > 0 {
            *buf.get_mut(written)? = b'.';
            written += 1;
        }
        let label = msg.get(index + 1..index + 1 + len)?;
        if written + label.len() > buf.len() {
            return None;
        }
        for (place, byte) in buf[written..written + label.len()].iter_mut().zip(label) {
            *place = byte.to_ascii_lowercase();
        }
        written += label.len();
        index += 1 + len;
    }
    None
}

pub(crate) fn ttl_seconds(max_ttl: i32) -> u32 {
    if max_ttl > 0 {
        u32::try_from(max_ttl).unwrap_or(u32::MAX)
    } else {
        60
    }
}

pub(crate) fn parse_sink(text: &str) -> Option<IpAddr> {
    let text = text.trim();
    if text.is_empty() {
        None
    } else {
        text.parse().ok()
    }
}
