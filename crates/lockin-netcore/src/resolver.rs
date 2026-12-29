use std::net::IpAddr;

use crate::dnsmsg::{self, LocalAnswer};
use crate::error::{Error, Result};
use crate::session::{DnsVerdict, Remembered, Session};

// CDN addresses can have many owners. Bound memory with LRU eviction of
// non-restricted entries so active hosts on shared CDNs are never silently dropped.
const MAX_NAMES_PER_IP: usize = 64;

pub(crate) enum DnsMatch {
    Miss,
    Known,
    /// Several live names; at least one is restricted for this caller.
    Restricted {
        any_allowed: bool,
    },
}

impl Session {
    /// Answers one DNS query into `out`. Does not allocate a `Vec` per call.
    ///
    /// # Errors
    ///
    /// [`Error::BadDns`] when the query is not one readable question.
    /// [`Error::ShortBuffer`] when `out` cannot hold the local answer.
    pub fn resolve(
        &mut self,
        query: &[u8],
        _now_unix_ms: i64,
        out: &mut [u8],
    ) -> Result<DnsVerdict> {
        let parsed = dnsmsg::question(query).ok_or(Error::BadDns)?;
        let name = parsed.name().ok_or(Error::BadDns)?;
        if !self.dns_allow_open(name) && self.names.blocked_for(self.app_id.as_str(), name) {
            let written = dnsmsg::write_local(
                query,
                &parsed,
                self.sink_ip(),
                self.local_dns_ttl(Some(name)),
                out,
            )?;
            return Ok(match written.kind {
                LocalAnswer::NxDomain => DnsVerdict::NxDomain { len: written.len },
                LocalAnswer::Sink => DnsVerdict::Sink { len: written.len },
            });
        }
        if self.forwarders().is_empty() {
            let len = dnsmsg::write_servfail(query, &parsed, out)?;
            return Ok(DnsVerdict::ServFail { len });
        }
        Ok(DnsVerdict::Forward)
    }

    #[must_use]
    pub fn forwarders(&self) -> &[String] {
        if let Some(resolver) = self.policy.resolver.as_ref()
            && !resolver.forwarders.is_empty()
        {
            return &resolver.forwarders;
        }
        if let Some(live) = &self.live {
            return &live.dns;
        }
        &[]
    }

    /// Caps TTLs, strips `ech` when the policy says so, and remembers allowed addresses.
    ///
    /// # Errors
    ///
    /// [`Error::BadDns`] when the message is not a readable response.
    /// [`Error::ShortBuffer`] when `out` is shorter than the rewritten message.
    pub fn take_upstream_dns(
        &mut self,
        message: &[u8],
        now_unix_ms: i64,
        out: &mut [u8],
    ) -> Result<usize> {
        let (len, learned) = dnsmsg::rewrite(message, self.max_ttl(), self.policy.strip_ech, out)?;
        for item in learned {
            self.remember(item.ip, &item.name, item.ttl, now_unix_ms);
        }
        Ok(len)
    }

    #[must_use]
    pub fn resolved_name(&mut self, ip: IpAddr, now_unix_ms: i64) -> Option<&str> {
        self.prune_expired(ip, now_unix_ms);
        self.resolved.get(&ip)?.last().map(|row| row.name.as_str())
    }

    fn prune_expired(&mut self, ip: IpAddr, now: i64) {
        if let Some(rows) = self.resolved.get_mut(&ip) {
            rows.retain(|row| row.expires_at_unix_ms > now);
            if rows.is_empty() {
                self.resolved.remove(&ip);
            }
        }
    }

    pub(crate) fn remembered_unexpired(&self, ip: IpAddr, now: i64) -> bool {
        self.resolved
            .get(&ip)
            .is_some_and(|rows| rows.iter().any(|row| row.expires_at_unix_ms > now))
    }

    pub(crate) fn remembered_has_name(&self, ip: IpAddr, name: &str, now: i64) -> bool {
        self.resolved.get(&ip).is_some_and(|rows| {
            rows.iter()
                .any(|row| row.expires_at_unix_ms > now && row.name.eq_ignore_ascii_case(name))
        })
    }

    pub(crate) fn sink_ip(&self) -> Option<IpAddr> {
        self.policy
            .resolver
            .as_ref()
            .and_then(|resolver| dnsmsg::parse_sink(&resolver.sinkhole_address))
    }

    pub(crate) fn max_ttl(&self) -> i32 {
        self.policy
            .resolver
            .as_ref()
            .map_or(0, |resolver| resolver.max_ttl_seconds)
    }

    /// Drops names learned from DNS and from inspected handshakes.
    pub fn forget_resolved(&mut self) {
        self.resolved.clear();
    }

    pub(crate) fn remember(&mut self, ip: IpAddr, name: &str, ttl: u32, now_unix_ms: i64) {
        if ttl == 0 || self.sink_ip() == Some(ip) {
            return;
        }
        // A companion host is stored even when this lookup has no app id, so the
        // later connection can allow that app and drop everyone else. Manual blocks stay forgotten.
        let manual = self.names.block_reason_for(self.app_id.as_str(), name)
            == Some(crate::names::BlockReason::Manual);
        let blocked_elsewhere = self.names.blocked_for(self.app_id.as_str(), name)
            && !self.names.app_allow_covers(name);
        if manual || blocked_elsewhere {
            return;
        }
        let expires_at_unix_ms = now_unix_ms.saturating_add(i64::from(ttl).saturating_mul(1000));
        let rows = self.resolved.entry(ip).or_default();
        rows.retain(|row| {
            row.expires_at_unix_ms > now_unix_ms && !row.name.eq_ignore_ascii_case(name)
        });
        if rows.len() >= MAX_NAMES_PER_IP {
            // Prefer evicting the oldest non-restricted entry so still-live restrictions stay pinned.
            let evict_idx = rows
                .iter()
                .position(|row| {
                    !self.names.blocked_for(self.app_id.as_str(), &row.name)
                        && !self.names.app_allow_covers(&row.name)
                })
                .unwrap_or(0);
            rows.remove(evict_idx);
        }
        rows.push(Remembered {
            name: name.to_owned(),
            expires_at_unix_ms,
        });
        if self.flow_dest == Some(ip) {
            self.flow_dest = None;
        }
    }

    /// DNS is only evidence about an address. Never copy a sibling's name
    /// onto a known flow or arbitrarily pick a winner on a shared address.
    pub(crate) fn copy_remembered(&mut self, ip: IpAddr, now: i64) -> DnsMatch {
        self.prune_expired(ip, now);
        let Some(rows) = self.resolved.get(&ip) else {
            return DnsMatch::Miss;
        };
        let sni = self.sni.as_str();
        if !sni.is_empty() {
            if rows.iter().any(|row| row.name.eq_ignore_ascii_case(sni)) {
                self.resolved_label.set(sni);
            }
        } else if let [row] = rows.as_slice() {
            self.resolved_label.set(&row.name);
        } else {
            let allowed = rows
                .iter()
                .filter(|row| {
                    !self.name_blocked_for_packet(&row.name)
                        && !self.browser_vpn_blocked(&row.name)
                        && !self.domain_name_denied(&row.name)
                })
                .count();
            if allowed != rows.len() {
                return DnsMatch::Restricted {
                    any_allowed: allowed != 0,
                };
            }
        }
        DnsMatch::Known
    }
}
