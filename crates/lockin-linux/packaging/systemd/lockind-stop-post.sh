#!/usr/bin/env bash
# Guaranteed clean teardown of Lock-In nftables tables, policy routes, & resolv.conf if lockind exits.
set -euo pipefail

nft delete table inet lockin_net 2>/dev/null || true
nft delete table inet lockin_browsers 2>/dev/null || true
ip rule del not fwmark 0x4c49 table 51820 priority 6000 2>/dev/null || true
ip rule del lookup main suppress_prefixlength 0 priority 5950 2>/dev/null || true
ip rule del not fwmark 0x4c49 table 51820 priority 100 2>/dev/null || true
ip rule del not fwmark 0x4c49 table 4200 2>/dev/null || true
ip -6 rule del not fwmark 0x4c49 table 51820 priority 6000 2>/dev/null || true
ip -6 rule del not fwmark 0x4c49 table 4200 2>/dev/null || true
ip route flush table 51820 2>/dev/null || true
ip -6 route flush table 51820 2>/dev/null || true
ip route flush table 4200 2>/dev/null || true
ip -6 route flush table 4200 2>/dev/null || true
if command -v resolvectl >/dev/null 2>&1; then
  resolvectl revert lockin0 2>/dev/null || true
fi
if [[ -f /run/lockin/resolv.conf.orig ]]; then
  cp /run/lockin/resolv.conf.orig /etc/resolv.conf 2>/dev/null || true
  rm -f /run/lockin/resolv.conf.orig 2>/dev/null || true
elif [[ -f /var/lib/lockin/resolv.conf.lockin-bak ]]; then
  cp /var/lib/lockin/resolv.conf.lockin-bak /etc/resolv.conf 2>/dev/null || true
fi
