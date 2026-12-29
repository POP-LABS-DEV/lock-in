import 'dart:typed_data';

import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

/// True when this record came from a daemon that did not send owner fields.
bool blockedRequestIsLegacy(BlockedRequest entry) {
  return entry.attributionKind ==
          AttributionKind.ATTRIBUTION_KIND_UNSPECIFIED &&
      entry.binaryName.isEmpty &&
      entry.desktopId.isEmpty &&
      entry.displayName.isEmpty &&
      entry.safeTarget.isEmpty &&
      entry.iconKey.isEmpty;
}

/// Grouping key. Distinct runtimes stay apart. A display name is never the key.
String blockedGroupKey(BlockedRequest entry) {
  if (blockedRequestIsLegacy(entry)) return entry.appId;
  switch (entry.attributionKind) {
    case AttributionKind.ATTRIBUTION_KIND_DESKTOP_APP:
      return entry.desktopId.isNotEmpty ? entry.desktopId : entry.binaryName;
    case AttributionKind.ATTRIBUTION_KIND_CLI_TOOL:
      return entry.binaryName;
    case AttributionKind.ATTRIBUTION_KIND_RUNTIME:
      return '${entry.binaryName}|${entry.safeTarget}';
    case AttributionKind.ATTRIBUTION_KIND_UID_ONLY:
      return 'uid:${entry.uid}';
    case AttributionKind.ATTRIBUTION_KIND_UNIDENTIFIED:
      return 'unidentified';
    case AttributionKind.ATTRIBUTION_KIND_NON_SOCKET:
      return 'non_socket';
    default:
      return entry.appId;
  }
}

/// TLS only when the bytes were a TLS record. Port 443 alone is TCP.
bool blockedTlsEvidence(BlockedRequest entry) {
  if (entry.isTlsHandshake0x16 || entry.hasTlsHandshakeType()) return true;
  switch (entry.parseOutcome) {
    case TlsParseOutcome.TLS_PARSE_OUTCOME_FOUND:
    case TlsParseOutcome.TLS_PARSE_OUTCOME_TRUNCATED_CLIENT_HELLO:
    case TlsParseOutcome.TLS_PARSE_OUTCOME_ECH_DETECTED:
    case TlsParseOutcome.TLS_PARSE_OUTCOME_MALFORMED_TLS:
      return true;
    default:
      return false;
  }
}

String blockedProtocolBadge(BlockedRequest entry) {
  if (entry.isDns) return 'DNS';
  if (entry.transport == Transport.TRANSPORT_QUIC) return 'QUIC';
  if (blockedTlsEvidence(entry)) return 'TLS';
  if (entry.transport == Transport.TRANSPORT_UDP) return 'UDP';
  if (entry.transport == Transport.TRANSPORT_TCP) return 'TCP';
  return 'IP';
}

/// `TCP (SYN)` belongs in the detail line, not the protocol badge.
String blockedProtocolDetail(BlockedRequest entry) {
  if (entry.isDns || !entry.isTcpSyn) return '';
  return 'TCP (SYN)';
}

/// A remembered DNS name or a parsed packet is not evidence of a rule match.
/// Use the recorded decision, even if the packet also has TLS diagnostics.
BlockedRequestCause blockedCause(BlockedRequest entry) {
  switch (entry.bypassKind) {
    case BypassKind.BYPASS_KIND_VPN_DOWN:
      return BlockedRequestCause.network;
    case BypassKind.BYPASS_KIND_ECH:
    case BypassKind.BYPASS_KIND_NO_SNI:
    case BypassKind.BYPASS_KIND_CLIENT_HELLO_TIMEOUT:
      return BlockedRequestCause.inspection;
    case BypassKind.BYPASS_KIND_UNRESOLVED_DESTINATION:
    case BypassKind.BYPASS_KIND_UPSTREAM_UNSIGNED:
    case BypassKind.BYPASS_KIND_BROWSER_VPN:
      return BlockedRequestCause.policy;
    default:
      return entry.outcome == FlowOutcome.FLOW_OUTCOME_BYPASS_BLOCKED
          ? BlockedRequestCause.inspection
          : BlockedRequestCause.policy;
  }
}

String blockedReason(BlockedRequest entry) {
  final reason = entry.reason.trim();
  if (reason.isNotEmpty) return reason;
  switch (entry.bypassKind) {
    case BypassKind.BYPASS_KIND_VPN_DOWN:
      return 'VPN not ready';
    case BypassKind.BYPASS_KIND_ECH:
      return 'Encrypted SNI (ECH) blocked';
    case BypassKind.BYPASS_KIND_CLIENT_HELLO_TIMEOUT:
      return 'Incomplete TLS handshake';
    case BypassKind.BYPASS_KIND_NO_SNI:
      return 'No SNI';
    case BypassKind.BYPASS_KIND_BROWSER_VPN:
      return 'Browser VPN extension';
    case BypassKind.BYPASS_KIND_UNRESOLVED_DESTINATION:
      return 'Unresolved IP';
    case BypassKind.BYPASS_KIND_UPSTREAM_UNSIGNED:
      return 'Unsigned upstream';
    default:
      return 'Reason not recorded';
  }
}

/// Only explain packet contents for a failed inspection, not a rule match.
String blockedReasonDetail(BlockedRequest entry) {
  if (entry.bypassKind != BypassKind.BYPASS_KIND_NO_SNI &&
      entry.bypassKind != BypassKind.BYPASS_KIND_CLIENT_HELLO_TIMEOUT) {
    return '';
  }
  if (entry.parseOutcome ==
      TlsParseOutcome.TLS_PARSE_OUTCOME_TRUNCATED_CLIENT_HELLO) {
    return 'Split TLS ClientHello';
  }
  if (entry.bypassKind != BypassKind.BYPASS_KIND_NO_SNI) return '';
  if (entry.isTcpSyn && !entry.rememberedDnsHit) {
    return 'No DNS record for this connection attempt.';
  }
  switch (entry.parseOutcome) {
    case TlsParseOutcome.TLS_PARSE_OUTCOME_MALFORMED_TLS:
      return 'Invalid TLS handshake';
    case TlsParseOutcome.TLS_PARSE_OUTCOME_EMPTY_PAYLOAD:
      return entry.isTcpSyn ? '' : 'No hostname in packet';
    case TlsParseOutcome.TLS_PARSE_OUTCOME_NOT_TLS:
      return entry.rememberedDnsHit
          ? 'Non-TLS packet'
          : 'Non-TLS packet without DNS record';
    default:
      return '';
  }
}

/// Policy ids for an allow. Never [BlockedRequest.displayName].
List<String> blockedPolicyIds(BlockedRequest entry) {
  if (blockedRequestIsLegacy(entry)) {
    return entry.appId.isEmpty ? const [] : [entry.appId];
  }
  final ids = <String>[];
  void add(String value) {
    final id = value.trim();
    if (id.isEmpty || ids.contains(id)) return;
    ids.add(id);
  }

  add(entry.desktopId);
  add(entry.binaryName);
  return ids;
}

BlockedRequestRow blockedRequestRow(
  BlockedRequest entry,
  List<AllowedHost> allowed,
  DateTime now,
  Map<String, InstalledApp> apps,
) {
  final legacy = blockedRequestIsLegacy(entry);
  final policyIds = blockedPolicyIds(entry);
  // Android returns -1 when the socket owner is unknown. The wire UID is u32.
  final unknownUid =
      entry.uid.toUnsigned(32) == 0xffffffff &&
      entry.appId.isEmpty &&
      policyIds.isEmpty &&
      entry.attributionKind != AttributionKind.ATTRIBUTION_KIND_NON_SOCKET;
  final glyph = unknownUid
      ? BlockedOwnerGlyph.warning
      : _glyph(entry.attributionKind, legacy);
  final title = unknownUid ? 'Unidentified owner' : _title(entry, apps, legacy);
  final ownerDetail = unknownUid ? '' : _ownerDetail(entry, legacy);
  final protocolDetail = blockedProtocolDetail(entry);
  final detail = [
    if (protocolDetail.isNotEmpty) protocolDetail,
    if (ownerDetail.isNotEmpty) ownerDetail,
  ].join(' · ');
  final destination = entry.host.isNotEmpty
      ? entry.host
      : (entry.destinationIp.isNotEmpty
            ? (entry.destinationPort > 0
                  ? '${entry.destinationIp}:${entry.destinationPort}'
                  : entry.destinationIp)
            : 'Unknown destination');
  final cause = blockedCause(entry);
  final group = blockedGroupKey(entry);
  final id =
      '${entry.host}|${entry.destinationIp}:${entry.destinationPort}|'
      '$group|${entry.uid}|${entry.appId}|${entry.transport.value}|'
      '${entry.reason}|${entry.isDns}|${entry.bypassKind.value}|'
      '${entry.outcome.value}';
  return BlockedRequestRow(
    id: id,
    host: entry.host,
    destination: destination,
    appId: policyIds.isNotEmpty ? policyIds.first : (legacy ? entry.appId : ''),
    appLabel: title,
    appImage: _icon(entry, apps, glyph, legacy),
    kindLabel: blockedProtocolBadge(entry),
    reason: blockedReason(entry),
    reasonDetail: blockedReasonDetail(entry),
    detail: detail,
    badge: _badge(entry.attributionKind, legacy),
    binaryName: entry.binaryName,
    desktopId: entry.desktopId,
    policyAppIds: policyIds,
    glyph: glyph,
    hitCount: entry.hitCount > 0 ? entry.hitCount : 1,
    ageLabel: _ageLabel(entry.lastAtUnixMs.toInt(), now),
    isDns: entry.isDns,
    cause: cause,
    alreadyAllowed:
        cause == BlockedRequestCause.policy &&
        entry.host.isNotEmpty &&
        _isHostAllowed(entry.host, policyIds, allowed),
  );
}

BlockedOwnerGlyph _glyph(AttributionKind kind, bool legacy) {
  if (legacy) return BlockedOwnerGlyph.app;
  switch (kind) {
    case AttributionKind.ATTRIBUTION_KIND_CLI_TOOL:
      return BlockedOwnerGlyph.terminal;
    case AttributionKind.ATTRIBUTION_KIND_RUNTIME:
      return BlockedOwnerGlyph.runtime;
    case AttributionKind.ATTRIBUTION_KIND_UID_ONLY:
    case AttributionKind.ATTRIBUTION_KIND_UNIDENTIFIED:
      return BlockedOwnerGlyph.warning;
    case AttributionKind.ATTRIBUTION_KIND_NON_SOCKET:
      return BlockedOwnerGlyph.packet;
    default:
      return BlockedOwnerGlyph.app;
  }
}

String _badge(AttributionKind kind, bool legacy) {
  if (legacy) return '';
  if (kind == AttributionKind.ATTRIBUTION_KIND_CLI_TOOL) return 'CLI tool';
  if (kind == AttributionKind.ATTRIBUTION_KIND_RUNTIME) return 'Runtime';
  return '';
}

String _title(
  BlockedRequest entry,
  Map<String, InstalledApp> apps,
  bool legacy,
) {
  if (legacy) return _legacyTitle(entry, apps);
  switch (entry.attributionKind) {
    case AttributionKind.ATTRIBUTION_KIND_DESKTOP_APP:
      if (entry.displayName.isNotEmpty) return entry.displayName;
      final app = _app(apps, entry.desktopId);
      if (app != null && app.label.isNotEmpty) return app.label;
      if (entry.desktopId.isNotEmpty) return entry.desktopId;
      if (entry.binaryName.isNotEmpty) return entry.binaryName;
      return _legacyTitle(entry, apps);
    case AttributionKind.ATTRIBUTION_KIND_CLI_TOOL:
      if (entry.binaryName.isNotEmpty) return entry.binaryName;
      return entry.appId.isNotEmpty ? entry.appId : 'CLI tool';
    case AttributionKind.ATTRIBUTION_KIND_RUNTIME:
      if (entry.displayName.isNotEmpty) return entry.displayName;
      if (entry.binaryName.isEmpty) {
        return entry.appId.isNotEmpty ? entry.appId : 'Runtime';
      }
      if (entry.safeTarget.isEmpty) return entry.binaryName;
      return '${entry.binaryName} (${entry.safeTarget})';
    case AttributionKind.ATTRIBUTION_KIND_UID_ONLY:
      return 'Unidentified (uid ${entry.uid})';
    case AttributionKind.ATTRIBUTION_KIND_UNIDENTIFIED:
      return 'Unidentified process';
    case AttributionKind.ATTRIBUTION_KIND_NON_SOCKET:
      return 'System / non-socket';
    default:
      return _legacyTitle(entry, apps);
  }
}

String _ownerDetail(BlockedRequest entry, bool legacy) {
  if (legacy) return '';
  switch (entry.attributionKind) {
    case AttributionKind.ATTRIBUTION_KIND_DESKTOP_APP:
      return entry.binaryName;
    case AttributionKind.ATTRIBUTION_KIND_RUNTIME:
      final parts = <String>[
        if (entry.binaryName.isNotEmpty) entry.binaryName,
        if (entry.safeTarget.isNotEmpty) entry.safeTarget,
      ];
      return parts.join(' · ');
    case AttributionKind.ATTRIBUTION_KIND_UID_ONLY:
      return 'The process exited before it could be identified.';
    case AttributionKind.ATTRIBUTION_KIND_UNIDENTIFIED:
      return 'The socket owner could not be identified.';
    case AttributionKind.ATTRIBUTION_KIND_NON_SOCKET:
      return 'This packet is not a TCP or UDP socket.';
    default:
      return '';
  }
}

String _legacyTitle(BlockedRequest entry, Map<String, InstalledApp> apps) {
  final app = _app(apps, entry.appId);
  if (app != null && app.label.isNotEmpty) return app.label;
  if (entry.appId.isNotEmpty) return entry.appId;
  if (entry.uid > 0) return 'UID ${entry.uid}';
  return 'System';
}

Uint8List? _icon(
  BlockedRequest entry,
  Map<String, InstalledApp> apps,
  BlockedOwnerGlyph glyph,
  bool legacy,
) {
  if (glyph != BlockedOwnerGlyph.app) return null;
  final keys = legacy
      ? <String>[entry.appId]
      : <String>[entry.desktopId, entry.iconKey, entry.appId];
  for (final key in keys) {
    final app = _app(apps, key);
    if (app != null && app.icon.isNotEmpty) {
      return Uint8List.fromList(app.icon);
    }
  }
  return null;
}

InstalledApp? _app(Map<String, InstalledApp> apps, String key) {
  if (key.isEmpty) return null;
  return apps[key] ?? apps[key.toLowerCase()];
}

bool _isHostAllowed(
  String host,
  List<String> appIds,
  List<AllowedHost> allowed,
) {
  if (appIds.isEmpty) return _ruleCovers(host, '', allowed);
  return appIds.every((id) => _ruleCovers(host, id, allowed));
}

bool _ruleCovers(String host, String appId, List<AllowedHost> allowed) {
  final lower = host.trim().toLowerCase();
  for (final entry in allowed) {
    if (entry.appId.isNotEmpty && entry.appId != appId) continue;
    final rule = entry.host.trim().toLowerCase();
    if (lower == rule || lower.endsWith('.$rule')) return true;
  }
  return false;
}

String _ageLabel(int atUnixMs, DateTime now) {
  if (atUnixMs <= 0) return '';
  final secs = (now.millisecondsSinceEpoch - atUnixMs) ~/ 1000;
  if (secs < 5) return 'just now';
  if (secs < 60) return '${secs}s ago';
  final mins = secs ~/ 60;
  if (mins < 60) return '${mins}m ago';
  return '${mins ~/ 60}h ago';
}
