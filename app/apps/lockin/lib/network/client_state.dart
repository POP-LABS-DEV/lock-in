import 'dart:typed_data';

import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

import 'network_status.dart';

NetworkHomeView homeFrom(Uint8List bytes, {Uint8List? runtime, DateTime? now}) {
  final state = _state(bytes);
  final active = _active(state);
  final name = active == null
      ? ''
      : (active.name.isEmpty ? active.id : active.name);
  final snapshot = runtimeFrom(runtime);
  final status = networkStatus(snapshot);
  final aged = _handshake(
    state.health.lastHandshakeUnixMs.toInt(),
    now ?? DateTime.now(),
  );
  final names = <String, String>{
    for (final tunnel in state.tunnels)
      tunnel.id: tunnel.name.isEmpty ? tunnel.id : tunnel.name,
  };
  // Core stores hops outer-first; display in Entry -> Exit order.
  final hops = [for (final id in _hops(state).reversed) names[id] ?? id];
  final totalAllowedBytes = state.byteCounts.counts.fold<int>(
    0,
    (acc, row) => acc + row.allowedBytes.toInt(),
  );
  final totalDroppedBytes = state.byteCounts.counts.fold<int>(
    0,
    (acc, row) => acc + row.droppedBytes.toInt(),
  );
  final tunnelRows = _tunnelRows(state);
  return NetworkHomeView(
    up: state.activeId.isNotEmpty,
    power: powerFor(state, status),
    handshake: _handshakeLine(status, aged),
    serviceNote: state.serviceNote,
    activeName: name,
    endpoint: active?.endpoint ?? '',
    modeLabel: _mode(state.health.runningMode),
    upstreamConnected: state.health.upstreamConnected,
    degradedReason: state.health.degradedReason,
    privateDnsDegraded: state.privateDnsDegraded,
    lockdown: state.lockdown,
    headline: status.title,
    pill: status.pill,
    detail: _detail(status, name),
    tone: status.tone,
    peer: status.peer,
    dns: status.dns,
    lockdownLabel: snapshot == null
        ? 'Unknown'
        : lockdownLine(snapshot.osLockdown),
    upstreamLabel: _upstream(status, name),
    protocol: active == null
        ? UpstreamProtocol.unspecified
        : _protocol(active.protocol),
    tailsocksLabel: bytes.isEmpty
        ? 'Unknown'
        : (state.tailsocksExcepted ? 'Excepted' : 'Not excepted'),
    tunnels: tunnelRows,
    hops: hops,
    configuredMode: state.configuredMode == NetworkMode.NETWORK_MODE_DNS_ONLY
        ? 'dns'
        : 'full',
    splitSummary: _splitSummary(state),
    onDemandLabel: _demandLabel(state.onDemand.mode),
    lanBypass: state.lanBypass,
    domainAllowCount: state.domainAllow.enabled
        ? state.domainAllow.names.length
        : 0,
    totalAllowed: totalAllowedBytes > 0 ? _bytes(totalAllowedBytes) : '',
    totalDropped: totalDroppedBytes > 0 ? _bytes(totalDroppedBytes) : '',
    totalAllowedBytes: totalAllowedBytes,
    totalDroppedBytes: totalDroppedBytes,
    blockedCount: state.blockedRequestCount,
    torStatus: state.torStatus,
    coexistMode: state.coexistMode,
    coexistFallbackDnsGuard: state.coexistFallbackDnsGuard,
    coexistOtherVpnIface: state.coexistOtherVpnIface,
    traffic: [
      for (final row in state.byteCounts.counts)
        TrafficRow(
          label: 'UID ${row.uid}',
          allowed: _bytes(row.allowedBytes.toInt()),
          dropped: _bytes(row.droppedBytes.toInt()),
          allowedBytes: row.allowedBytes.toInt(),
          droppedBytes: row.droppedBytes.toInt(),
        ),
    ],
  );
}

UpstreamListView upstreamsFrom(Uint8List bytes) {
  final state = _state(bytes);
  return UpstreamListView(
    noUpstreamActive: state.activeId.isEmpty,
    vpnRunning: state.serviceRunning,
    torStatus: state.torStatus,
    tunnels: _tunnelRows(state),
  );
}

TunnelSettingsView tunnelFrom(
  Uint8List bytes,
  List<SplitApp> apps,
  String? appsNote, {
  Uint8List? runtime,
}) {
  final state = _state(bytes);
  final byId = <String, TunnelSummary>{
    for (final tunnel in state.tunnels) tunnel.id: tunnel,
  };
  return TunnelSettingsView(
    apps: [
      for (final app in apps)
        SplitApp(
          packageName: app.packageName,
          label: app.label,
          route: _route(app.packageName, state),
          image: app.image,
        ),
    ],
    appsNote: appsNote,
    domainAllow: state.domainAllow.enabled,
    domains: state.domainAllow.names.toList(),
    lanBypass: state.lanBypass,
    // Core stores hops outer-first; display in Entry -> Exit order.
    hops: [
      for (final id in _hops(state).reversed)
        HopStop(
          id: id,
          name: (byId[id] == null || byId[id]!.name.isEmpty)
              ? id
              : byId[id]!.name,
          protocol: byId[id] == null
              ? UpstreamProtocol.unspecified
              : _protocol(byId[id]!.protocol),
        ),
    ],
    availableHops: _tunnelRows(state),
    torStatus: state.torStatus,
    onDemand: _demand(state.onDemand.mode),
    ssids: state.onDemand.ssids.toList(),
    vpnMode: state.configuredMode == NetworkMode.NETWORK_MODE_DNS_ONLY
        ? 'dns'
        : 'full',
    power: powerFor(state, networkStatus(runtimeFrom(runtime))),
    lockdownLabel: bytes.isEmpty ? null : (state.lockdown ? 'On' : 'Off'),
  );
}

List<UpstreamRow> _tunnelRows(NetworkClientState state) {
  final torStatus = state.torStatus;
  return [
    for (final tunnel in state.tunnels)
      _rowFor(
        tunnel,
        state.activeId,
        state.health.upstreamConnected,
        torStatus,
      ),
  ];
}

UpstreamRow _rowFor(
  TunnelSummary tunnel,
  String activeId,
  bool upstreamConnected,
  String torStatus,
) {
  final proto = _protocol(tunnel.protocol);
  final isTor = proto == UpstreamProtocol.tor;
  final torReady = torStatus == 'ready';
  final statusLabel = isTor ? _torStatusPill(torStatus) : '';
  return UpstreamRow(
    id: tunnel.id,
    name: tunnel.name.isEmpty ? tunnel.id : tunnel.name,
    endpoint: tunnel.endpoint,
    active: tunnel.id == activeId,
    protocol: proto,
    link: tunnel.id == activeId && upstreamConnected
        ? UpstreamLink.connected
        : UpstreamLink.unspecified,
    statusLabel: statusLabel,
    ready: !isTor || torReady,
  );
}

String _torStatusPill(String raw) {
  if (raw == 'ready') return 'Ready';
  if (raw == 'dormant') return 'Dormant';
  if (raw == 'failed') return 'Failed';
  if (raw.startsWith('bootstrapping:')) {
    return 'Bootstrapping ${raw.substring('bootstrapping:'.length)}%';
  }
  return 'Not ready';
}

/// Start does not need an imported WireGuard profile. Cancel and stop do not either.
VpnPower powerFor(NetworkClientState state, NetworkStatus status) {
  var action = status.action;
  var label = status.footer;
  if (status.title == 'Unknown') {
    action = state.serviceRunning ? FooterAction.stop : FooterAction.start;
    label = state.serviceRunning ? 'Stop' : 'Start networking';
  }
  return VpnPower(
    running: action == FooterAction.stop,
    action: action,
    label: label,
  );
}

/// The picked upstream's display name, or empty.
String activeNameFrom(Uint8List bytes) {
  final active = _active(_state(bytes));
  if (active == null) return '';
  return active.name.isEmpty ? active.id : active.name;
}

String _handshakeLine(NetworkStatus status, String aged) {
  if (status.handshake == 'Historical') return 'Historical handshake';
  if (status.peer == 'Peer contacted') return aged;
  return '';
}

String _detail(NetworkStatus status, String name) {
  if (status.detail.isNotEmpty) return status.detail;
  if (status.title == 'Networking inactive' && name.isNotEmpty) {
    return '$name is selected.';
  }
  return '';
}

String _upstream(NetworkStatus status, String name) {
  if (status.title == 'Local networking active') return 'Disconnected';
  if (status.title == 'Unknown') return 'Unknown';
  if (name.isNotEmpty) return name;
  if (status.title == 'Networking inactive') return 'None picked';
  return 'Unknown';
}

String _handshake(int atUnixMs, DateTime now) {
  if (atUnixMs <= 0) return '';
  final seconds = (now.millisecondsSinceEpoch - atUnixMs) ~/ 1000;
  if (seconds < 5) return 'Handshake just now';
  if (seconds < 120) return 'Handshake $seconds s ago';
  return 'Handshake ${seconds ~/ 60} min ago';
}

List<SplitApp> splitAppsFrom(Uint8List appBytes, Uint8List stateBytes) {
  if (appBytes.isEmpty) return const [];
  final state = _state(stateBytes);
  final installed = InstalledApps.fromBuffer(appBytes);
  return [
    for (final app in installed.apps)
      if (app.packageName.isNotEmpty)
        SplitApp(
          packageName: app.packageName,
          label: app.label.isEmpty ? app.packageName : app.label,
          route: _route(app.packageName, state),
          image: app.icon.isEmpty ? null : Uint8List.fromList(app.icon),
        ),
  ];
}

NetworkClientState _state(Uint8List bytes) {
  if (bytes.isEmpty) return NetworkClientState();
  try {
    return NetworkClientState.fromBuffer(bytes);
  } catch (_) {
    return NetworkClientState();
  }
}

TunnelSummary? _active(NetworkClientState state) {
  for (final tunnel in state.tunnels) {
    if (tunnel.id == state.activeId) return tunnel;
  }
  return null;
}

String _route(String packageName, NetworkClientState state) {
  if (state.excludedPackages.contains(packageName)) return 'excluded';
  if (state.includedPackages.contains(packageName)) return 'included';
  return 'tunnel';
}

List<String> _hops(NetworkClientState state) {
  for (final tunnel in state.tunnels) {
    if (tunnel.hops.isNotEmpty) return tunnel.hops.toList();
  }
  return const [];
}

UpstreamProtocol _protocol(TunnelProtocol protocol) {
  if (protocol == TunnelProtocol.TUNNEL_PROTOCOL_WIREGUARD) {
    return UpstreamProtocol.wireGuard;
  }
  if (protocol == TunnelProtocol.TUNNEL_PROTOCOL_OPENVPN) {
    return UpstreamProtocol.openVpn;
  }
  if (protocol == TunnelProtocol.TUNNEL_PROTOCOL_TOR) {
    return UpstreamProtocol.tor;
  }
  return UpstreamProtocol.unspecified;
}

String _mode(NetworkMode mode) {
  if (mode == NetworkMode.NETWORK_MODE_FULL_VPN) return 'Full VPN';
  if (mode == NetworkMode.NETWORK_MODE_DNS_ONLY) return 'DNS only';
  if (mode == NetworkMode.NETWORK_MODE_OFF) return 'Off';
  return 'Unknown';
}

String _demand(OnDemandMode mode) {
  if (mode == OnDemandMode.ON_DEMAND_MODE_NEVER) return 'never';
  if (mode == OnDemandMode.ON_DEMAND_MODE_WIFI_ONLY) return 'wifi_only';
  if (mode == OnDemandMode.ON_DEMAND_MODE_UNMETERED_ONLY) {
    return 'unmetered_only';
  }
  if (mode == OnDemandMode.ON_DEMAND_MODE_SSID_ALLOW) return 'ssid_allow';
  return 'always';
}

String _demandLabel(OnDemandMode mode) {
  if (mode == OnDemandMode.ON_DEMAND_MODE_NEVER) return 'Never';
  if (mode == OnDemandMode.ON_DEMAND_MODE_WIFI_ONLY) return 'Wi-Fi only';
  if (mode == OnDemandMode.ON_DEMAND_MODE_UNMETERED_ONLY) return 'Unmetered';
  if (mode == OnDemandMode.ON_DEMAND_MODE_SSID_ALLOW) return 'Named networks';
  return 'Always';
}

String _splitSummary(NetworkClientState state) {
  final bypassed = state.excludedPackages.length;
  final included = state.includedPackages.length;
  if (included > 0) return '$included included';
  if (bypassed > 0) return '$bypassed bypassed';
  return '';
}

String _bytes(int value) {
  if (value < 1000) return '$value B';
  if (value < 1000000) return '${value ~/ 1000} kB';
  final megabytes = value / 1000000;
  final digits = megabytes >= 10 ? 0 : 1;
  return '${megabytes.toStringAsFixed(digits)} MB';
}

OnDemandRules onDemandRules(String mode, List<String> ssids) {
  return OnDemandRules(mode: _demandMode(mode), ssids: ssids);
}

OnDemandMode _demandMode(String mode) {
  if (mode == 'never') return OnDemandMode.ON_DEMAND_MODE_NEVER;
  if (mode == 'wifi_only') return OnDemandMode.ON_DEMAND_MODE_WIFI_ONLY;
  if (mode == 'unmetered_only') {
    return OnDemandMode.ON_DEMAND_MODE_UNMETERED_ONLY;
  }
  if (mode == 'ssid_allow') return OnDemandMode.ON_DEMAND_MODE_SSID_ALLOW;
  return OnDemandMode.ON_DEMAND_MODE_ALWAYS;
}
