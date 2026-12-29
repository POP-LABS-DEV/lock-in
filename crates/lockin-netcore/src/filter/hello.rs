//! Bounded TCP `ClientHello` inspection shared by Direct and encrypted tunnels.

use lockin_proto::network::v1::{
    BypassKind, FlowOutcome, TlsParseOutcome, Transport, UnresolvedAction,
};

use super::hello_key;
use super::tcp::{self, seq_advance, tcp_rst, tcp_seq_flags};
use crate::error::Result;
use crate::packet::{self, View};
use crate::quic::{self, TlsInvalid, TlsRead};
use crate::route::Path;
use crate::session::{
    Egress, HELLO_HOLD_BYTES, HELLO_HOLD_CAP, HELLO_HOLD_SEGMENTS, HELLO_HOLD_TIMEOUT_MS,
    HelloHold, HelloKey, PacketDecision, Session,
};

// A TCP segment can end anywhere, even before the record length or type.
fn read_hello(payload: &[u8]) -> TlsRead {
    if payload.len() < 6
        && payload.first() == Some(&0x16)
        && payload.get(1).is_none_or(|b| *b == 3)
        && payload.get(2).is_none_or(|b| matches!(b, 1..=4))
    {
        return TlsRead::NeedMoreBytes {
            expected_record_len: 0,
        };
    }
    quic::tls_sni(payload)
}

impl Session {
    /// Firefox GREASE uses real HPKE suite ids and still sends the site name.
    /// Judge that name when DNS agrees, or when this address has no DNS name yet.
    /// A different outer name on a remembered address stays an ECH reset.
    fn accept_named_ech(
        &self,
        read: TlsRead,
        dest: std::net::IpAddr,
        payload: &[u8],
        now: i64,
    ) -> TlsRead {
        let TlsRead::NoSniOrInvalid(TlsInvalid::EchDetected {
            outer_sni: Some(name),
        }) = read
        else {
            return read;
        };
        if !quic::tls_record_has_real_ech(payload)
            || !self.remembered_unexpired(dest, now)
            || self.remembered_has_name(dest, &name, now)
        {
            TlsRead::Found(name)
        } else {
            TlsRead::NoSniOrInvalid(TlsInvalid::EchDetected {
                outer_sni: Some(name),
            })
        }
    }
}

impl HelloHold {
    /// Require contiguous TCP bytes. A retransmission may overlap only when
    /// those bytes agree with the prefix that will actually be forwarded.
    fn append(&mut self, packet: &[u8], view: &View<'_>) -> Option<()> {
        let (seq, flags) = tcp_seq_flags(packet)?;
        let behind = usize::try_from(self.next_seq.wrapping_sub(seq)).ok()?;
        let start = self.tls.len().checked_sub(behind)?;
        let repeated = behind.min(view.payload.len());
        if self.tls[start..start + repeated] != view.payload[..repeated] {
            return None;
        }
        let extra = &view.payload[repeated..];
        if extra.is_empty() {
            return Some(());
        }
        if self.packets.len() >= HELLO_HOLD_SEGMENTS
            || self.tls.len().saturating_add(extra.len()) > HELLO_HOLD_BYTES
        {
            return None;
        }
        self.tls.extend_from_slice(extra);
        self.packets.push(packet.to_vec());
        self.next_seq = seq.wrapping_add(seq_advance(flags, view.payload.len()));
        Some(())
    }
}

impl Session {
    fn note_tls_read(&mut self, read: &TlsRead) {
        self.parse_outcome = i32::from(match read {
            TlsRead::Found(_) => TlsParseOutcome::Found,
            TlsRead::NeedMoreBytes { .. } => TlsParseOutcome::TruncatedClientHello,
            TlsRead::NoSniOrInvalid(TlsInvalid::EchDetected { .. }) => TlsParseOutcome::EchDetected,
            TlsRead::NoSniOrInvalid(TlsInvalid::MalformedTls) => TlsParseOutcome::MalformedTls,
            TlsRead::NoSniOrInvalid(TlsInvalid::NoSniExtension | TlsInvalid::NotClientHello(_)) => {
                TlsParseOutcome::Unspecified
            }
        });
    }

    pub(super) fn prepare_tcp_hello(
        &mut self,
        uid: u32,
        packet: &[u8],
        view: &View<'_>,
        now: i64,
        scratch: &mut [u8],
    ) -> Result<Option<PacketDecision>> {
        if view.transport != Transport::Tcp {
            return Ok(None);
        }
        let key = hello_key(uid, view);
        if let Some(mut hold) = self.hello_holds.remove(&key) {
            self.hello_order.retain(|item| *item != key);
            if now.saturating_sub(hold.started_ms) >= HELLO_HOLD_TIMEOUT_MS
                || hold.app_id != self.app_id.as_str()
                || hold.attr.binary_name != self.attr.binary_name
                || hold.attr.desktop_id != self.attr.desktop_id
                || hold.append(packet, view).is_none()
            {
                return Ok(Some(self.incomplete(uid, view, packet, now, scratch)));
            }
            let read = self.accept_named_ech(read_hello(&hold.tls), view.dest, &hold.tls, now);
            self.note_tls_read(&read);
            // Diagnose the handshake that actually decided the flow, not
            // unrelated bytes at the beginning of the final TCP segment.
            let view = &View {
                payload: &hold.tls,
                ..*view
            };
            let decision = match read {
                TlsRead::NeedMoreBytes { .. } => {
                    let decision = self.hold_decision(uid, view, now);
                    self.store_hold(key, hold);
                    decision
                }
                TlsRead::Found(name) => {
                    self.sni.set(&name);
                    self.finish_found(uid, hold.packets, view, now, scratch)?
                }
                TlsRead::NoSniOrInvalid(invalid) => {
                    let kind = if matches!(invalid, TlsInvalid::EchDetected { .. }) {
                        BypassKind::Ech
                    } else {
                        BypassKind::NoSni
                    };
                    self.rst_blocked(
                        uid,
                        view,
                        packet,
                        now,
                        scratch,
                        FlowOutcome::BypassBlocked,
                        kind,
                    )
                }
            };
            return Ok(Some(decision));
        }
        if view.payload.first() != Some(&0x16) {
            return Ok(None);
        }
        let read = self.accept_named_ech(read_hello(view.payload), view.dest, view.payload, now);
        self.note_tls_read(&read);
        match read {
            TlsRead::Found(name) => {
                self.sni.set(&name);
                Ok(None)
            }
            TlsRead::NeedMoreBytes { .. } => {
                Ok(Some(self.begin_hello_hold(uid, packet, view, now, scratch)))
            }
            TlsRead::NoSniOrInvalid(TlsInvalid::EchDetected { .. }) => Ok(Some(self.rst_blocked(
                uid,
                view,
                packet,
                now,
                scratch,
                FlowOutcome::BypassBlocked,
                BypassKind::Ech,
            ))),
            TlsRead::NoSniOrInvalid(TlsInvalid::NotClientHello(_)) => {
                if self.physical_forward() == Some(true)
                    || (self.active_flow_allowed(uid, view, now)
                        && !self.resolved_label.as_str().is_empty())
                {
                    return Ok(None);
                }
                Ok(Some(self.drop_bypass(
                    uid,
                    Some(view),
                    now,
                    BypassKind::NoSni,
                )))
            }
            TlsRead::NoSniOrInvalid(TlsInvalid::NoSniExtension | TlsInvalid::MalformedTls) => {
                Ok(None)
            }
        }
    }

    fn incomplete(
        &mut self,
        uid: u32,
        view: &View<'_>,
        packet: &[u8],
        now: i64,
        scratch: &mut [u8],
    ) -> PacketDecision {
        self.parse_outcome = i32::from(TlsParseOutcome::TruncatedClientHello);
        self.rst_blocked(
            uid,
            view,
            packet,
            now,
            scratch,
            FlowOutcome::BypassBlocked,
            BypassKind::ClientHelloTimeout,
        )
    }

    fn begin_hello_hold(
        &mut self,
        uid: u32,
        packet: &[u8],
        view: &View<'_>,
        now: i64,
        scratch: &mut [u8],
    ) -> PacketDecision {
        // A policy refresh or handover may have lost the original SYN. No
        // hello bytes leave until a complete name passes this route's checks.
        if self.physical_forward() != Some(true) && !self.encrypted_tunnel_live(now) {
            return self.drop_bypass(uid, Some(view), now, BypassKind::ClientHelloTimeout);
        }
        let Some((seq, flags)) = tcp_seq_flags(packet) else {
            return self.incomplete(uid, view, packet, now, scratch);
        };
        if view.payload.len() > HELLO_HOLD_BYTES {
            return self.incomplete(uid, view, packet, now, scratch);
        }
        let hold = HelloHold {
            packets: vec![packet.to_vec()],
            tls: view.payload.to_vec(),
            next_seq: seq.wrapping_add(seq_advance(flags, view.payload.len())),
            started_ms: now,
            app_id: self.app_id.as_str().to_owned(),
            attr: self.attr.clone(),
        };
        let evicted = if self.hello_holds.len() >= HELLO_HOLD_CAP {
            self.evict_oldest_hold(now, scratch)
        } else {
            None
        };
        self.store_hold(hello_key(uid, view), hold);
        evicted.unwrap_or_else(|| self.hold_decision(uid, view, now))
    }

    fn finish_found(
        &mut self,
        uid: u32,
        packets: Vec<Vec<u8>>,
        view: &View<'_>,
        now: i64,
        scratch: &mut [u8],
    ) -> Result<PacketDecision> {
        let rst_packet = packets.last().map_or(&[][..], Vec::as_slice);
        let name = self.sni.as_str();
        let denied = if let Some(kind) = self.blocked_name_kind(name) {
            Some((FlowOutcome::Blocked, kind))
        } else if self.domain_denied() {
            Some((FlowOutcome::Blocked, BypassKind::Unspecified))
        } else if self.policy.unresolved() == UnresolvedAction::Block
            && !self.remembered_unexpired(view.dest, now)
            && !self.excepted(self.app_id.as_str(), uid)
        {
            Some((
                FlowOutcome::BypassBlocked,
                BypassKind::UnresolvedDestination,
            ))
        } else {
            None
        };
        if let Some((outcome, kind)) = denied {
            return Ok(self.rst_blocked(uid, view, rst_packet, now, scratch, outcome, kind));
        }
        let first = &packets[0];
        if self.physical_forward() == Some(true) {
            if self.path_for(uid, Some(view)) != Path::Straight || !self.direct_carrier(Some(view))
            {
                return Ok(self.rst_blocked(
                    uid,
                    view,
                    rst_packet,
                    now,
                    scratch,
                    FlowOutcome::BypassBlocked,
                    BypassKind::VpnDown,
                ));
            }
            let Some(len) = tcp::coalesce(first, view.payload, view.tcp_flags, scratch) else {
                return Ok(self.incomplete(uid, view, rst_packet, now, scratch));
            };
            self.record_allowed_flow(uid, view, now);
            let decision = self.note_packet(
                uid,
                Some(view),
                now,
                Transport::Tcp,
                FlowOutcome::Allowed,
                BypassKind::Unspecified,
                Egress::Relay { len },
            );
            return Ok(self.counted(decision, len));
        }
        if self.path_for(uid, Some(view)) != Path::Tunnel
            || self.pending_seal.len() + packets.len() - 1 > HELLO_HOLD_CAP * HELLO_HOLD_SEGMENTS
        {
            return Ok(self.incomplete(uid, view, rst_packet, now, scratch));
        }
        let decision = self.allow(uid, first, Some(view), now, scratch, false)?;
        if matches!(decision.egress, Egress::Upstream { .. }) {
            self.pending_seal.extend(packets.into_iter().skip(1));
        }
        Ok(decision)
    }

    fn hold_decision(&mut self, uid: u32, view: &View<'_>, now_unix_ms: i64) -> PacketDecision {
        self.note_packet(
            uid,
            Some(view),
            now_unix_ms,
            Transport::Tcp,
            FlowOutcome::Allowed,
            BypassKind::Unspecified,
            Egress::Drop,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn rst_blocked(
        &mut self,
        uid: u32,
        view: &View<'_>,
        packet: &[u8],
        now_unix_ms: i64,
        scratch: &mut [u8],
        outcome: FlowOutcome,
        bypass: BypassKind,
    ) -> PacketDecision {
        self.revoke_flow(uid, view);
        let egress = match tcp_rst(packet, scratch) {
            Some(len) => Egress::Inject { len },
            None => Egress::Drop,
        };
        self.note_packet(
            uid,
            Some(view),
            now_unix_ms,
            Transport::Unspecified,
            outcome,
            bypass,
            egress,
        )
    }

    fn store_hold(&mut self, key: HelloKey, hold: crate::session::HelloHold) {
        self.hello_order.push_back(key);
        self.hello_holds.insert(key, hold);
    }

    fn evict_oldest_hold(&mut self, now: i64, scratch: &mut [u8]) -> Option<PacketDecision> {
        let key = self.hello_order.pop_front()?;
        let hold = self.hello_holds.remove(&key)?;
        let packet = hold.packets.first()?;
        let view = packet::parse(packet)?;
        let saved_app = self.app_id.as_str().to_owned();
        let saved_attr = std::mem::replace(&mut self.attr, hold.attr);
        self.app_id.set(&hold.app_id);
        let decision = self.incomplete(key.0, &view, packet, now, scratch);
        self.app_id.set(&saved_app);
        self.attr = saved_attr;
        Some(decision)
    }
}
