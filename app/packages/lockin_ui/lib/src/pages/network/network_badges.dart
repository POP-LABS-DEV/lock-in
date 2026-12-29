import 'package:flutter/material.dart';

import '../../colors.dart';
import '../../lockin_pill.dart';

/// Set by the caller. Unspecified draws nothing, so a missing fact is not a protocol.
enum UpstreamProtocol { unspecified, wireGuard, openVpn, tor }

/// Set by the caller. Unspecified is not Off and not Connected.
enum UpstreamLink { unspecified, off, connecting, connected, failed }

class ProtocolBadge extends StatelessWidget {
  const ProtocolBadge({super.key, required this.protocol});

  final UpstreamProtocol protocol;

  @override
  Widget build(BuildContext context) {
    final painted = switch (protocol) {
      UpstreamProtocol.unspecified => null,
      UpstreamProtocol.wireGuard => ('WireGuard', LockinTone.accent),
      UpstreamProtocol.openVpn => ('OpenVPN', LockinTone.info),
      UpstreamProtocol.tor => ('Tor', LockinTone.ok),
    };
    if (painted == null) return const SizedBox.shrink();
    return LockinPill(label: painted.$1, tone: painted.$2);
  }
}

class LinkBadge extends StatelessWidget {
  const LinkBadge({super.key, required this.link});

  final UpstreamLink link;

  @override
  Widget build(BuildContext context) {
    final painted = switch (link) {
      UpstreamLink.unspecified => null,
      UpstreamLink.off => ('Off', LockinTone.neutral),
      UpstreamLink.connecting => ('Connecting', LockinTone.info),
      UpstreamLink.connected => ('Connected', LockinTone.ok),
      UpstreamLink.failed => ('Failed', LockinTone.danger),
    };
    if (painted == null) return const SizedBox.shrink();
    return LockinPill(label: painted.$1, tone: painted.$2, dot: true);
  }
}

IconData protocolIcon(UpstreamProtocol protocol) {
  return switch (protocol) {
    UpstreamProtocol.wireGuard => Icons.shield_outlined,
    UpstreamProtocol.openVpn => Icons.vpn_key_outlined,
    UpstreamProtocol.tor => Icons.hub_outlined,
    UpstreamProtocol.unspecified => Icons.vpn_lock_outlined,
  };
}

LockinTone protocolTone(UpstreamProtocol protocol) {
  return switch (protocol) {
    UpstreamProtocol.wireGuard => LockinTone.accent,
    UpstreamProtocol.openVpn => LockinTone.info,
    UpstreamProtocol.tor => LockinTone.ok,
    UpstreamProtocol.unspecified => LockinTone.neutral,
  };
}
