import 'dart:typed_data';

import '../../colors.dart';
import 'blocked_request_cause.dart';
import 'network_badges.dart';

export 'blocked_request_cause.dart';

/// What the network screens draw. The app fills these from protobuf.
class TrafficRow {
  const TrafficRow({
    required this.label,
    required this.allowed,
    required this.dropped,
    this.allowedBytes = 0,
    this.droppedBytes = 0,
  });

  final String label;
  final String allowed;
  final String dropped;
  final int allowedBytes;
  final int droppedBytes;
}

/// Which existing command the footer may call. [none] draws no button.
enum FooterAction { start, stop, cancel, none }

/// The start, stop, or cancel action. [blocked] says why start is unavailable,
/// and is empty when it can be pressed. [action] null follows [running]:
/// stop when the service flag is set, start when it is not.
class VpnPower {
  const VpnPower({
    required this.running,
    this.blocked = '',
    this.action,
    this.label = '',
  });

  static const off = VpnPower(running: false);

  final bool running;
  final String blocked;
  final FooterAction? action;
  final String label;
}

class NetworkHomeView {
  const NetworkHomeView({
    required this.up,
    required this.activeName,
    required this.endpoint,
    required this.modeLabel,
    required this.upstreamConnected,
    required this.degradedReason,
    required this.privateDnsDegraded,
    required this.lockdown,
    required this.traffic,
    this.power = VpnPower.off,
    this.handshake = '',
    this.serviceNote = '',
    this.headline = 'Unknown',
    this.pill = 'Unknown',
    this.detail = '',
    this.tone = LockinTone.neutral,
    this.peer = 'Unknown',
    this.dns = 'Unknown',
    this.lockdownLabel = 'Unknown',
    this.upstreamLabel = '',
    this.protocol = UpstreamProtocol.unspecified,
    this.tailsocksLabel = 'Unknown',
    this.showTailsocks = false,
    this.tunnels = const [],
    this.hops = const [],
    this.configuredMode = '',
    this.splitSummary = '',
    this.onDemandLabel = '',
    this.lanBypass = false,
    this.domainAllowCount = 0,
    this.totalAllowed = '',
    this.totalDropped = '',
    this.totalAllowedBytes = 0,
    this.totalDroppedBytes = 0,
    this.blockedCount = 0,
    this.allowedHostCount = 0,
    this.torStatus = '',
    this.coexistMode = false,
    this.coexistFallbackDnsGuard = false,
    this.coexistOtherVpnIface = '',
  });

  static const down = NetworkHomeView(
    up: false,
    activeName: '',
    endpoint: '',
    modeLabel: 'Unknown',
    upstreamConnected: false,
    degradedReason: '',
    privateDnsDegraded: false,
    lockdown: false,
    traffic: [],
  );

  /// An upstream is picked. The VPN itself may still be off; see [power].
  final bool up;
  final VpnPower power;

  /// "Handshake 12 s ago", "Historical handshake", or empty.
  final String handshake;

  /// Why the service last stopped or refused. Empty when there is nothing to say.
  final String serviceNote;
  final String activeName;
  final String endpoint;
  final String modeLabel;

  /// Old client flag. Not peer contact and not a usable route.
  final bool upstreamConnected;
  final String degradedReason;
  final bool privateDnsDegraded;
  final bool lockdown;

  /// Coordinator title. Unknown when the snapshot did not say.
  final String headline;
  final String pill;
  final String detail;
  final LockinTone tone;

  /// Peer contact. Not "Live" for a historical handshake.
  final String peer;

  /// Resolver health. Independent of [peer].
  final String dns;

  /// Observed lockdown. Unknown when the snapshot did not say.
  final String lockdownLabel;

  /// Selected upstream label. Empty lets the screen say Unknown.
  final String upstreamLabel;

  /// Blank until the caller knows the protocol. The screen does not guess.
  final UpstreamProtocol protocol;

  /// Excepted, Not excepted, or Unknown. Not a Tailscale VPN session.
  final String tailsocksLabel;

  /// The TailSocks row is drawn only when that package is installed.
  final bool showTailsocks;
  final List<TrafficRow> traffic;

  /// Saved upstreams for quick server switching on the VPN home screen.
  final List<UpstreamRow> tunnels;

  /// Active multi-hop route labels, in order.
  final List<String> hops;

  /// Configured policy mode: `'full'`, `'dns'`, or empty when unknown.
  final String configuredMode;

  /// Compact split-tunnel summary, e.g. `'2 bypassed'` or `'All apps'`.
  final String splitSummary;

  /// Human-readable on-demand rule, e.g. `'Wi-Fi only'` or `'Always'`.
  final String onDemandLabel;
  final bool lanBypass;
  final int domainAllowCount;
  final String totalAllowed;
  final String totalDropped;
  final int totalAllowedBytes;
  final int totalDroppedBytes;
  final int blockedCount;
  final int allowedHostCount;
  final String torStatus;
  final bool coexistMode;
  final bool coexistFallbackDnsGuard;
  final String coexistOtherVpnIface;
}

/// How a blocked row draws its avatar. [app] is a real icon or a letter.
enum BlockedOwnerGlyph { app, terminal, runtime, warning, packet }

/// One grouped blocked network request shown in [BlockedRequestsScreen].
class BlockedRequestRow {
  const BlockedRequestRow({
    required this.id,
    required this.host,
    required this.destination,
    required this.appId,
    required this.appLabel,
    required this.kindLabel,
    required this.reason,
    required this.hitCount,
    required this.ageLabel,
    this.appImage,
    this.isDns = false,
    this.cause = BlockedRequestCause.policy,
    this.alreadyAllowed = false,
    this.badge = '',
    this.detail = '',
    this.reasonDetail = '',
    this.binaryName = '',
    this.desktopId = '',
    this.policyAppIds = const [],
    this.glyph = BlockedOwnerGlyph.app,
  });

  final String id;

  /// Domain name when available; empty for raw IP/bypass drops.
  final String host;
  final String destination;

  /// First policy id. Allow actions use [policyAppIds] when that list is set.
  final String appId;
  final String appLabel;
  final Uint8List? appImage;
  final String kindLabel;
  final String reason;
  final int hitCount;
  final String ageLabel;
  final bool isDns;
  final BlockedRequestCause cause;
  final bool alreadyAllowed;

  /// `CLI tool` or `Runtime`. Empty for a desktop app and older rows.
  final String badge;

  /// Binary name, runtime target, or why the owner is unidentified.
  final String detail;

  /// Extra line under [reason], such as a split ClientHello.
  final String reasonDetail;
  final String binaryName;
  final String desktopId;

  /// Policy ids for an allow or rule. Never a display string.
  final List<String> policyAppIds;
  final BlockedOwnerGlyph glyph;

  bool get canAllow =>
      cause == BlockedRequestCause.policy && host.isNotEmpty && !alreadyAllowed;

  /// Ids stored on an allow. Older rows fall back to [appId].
  List<String> get allowAppIds => policyAppIds.isNotEmpty
      ? policyAppIds
      : (appId.isEmpty ? const <String>[] : <String>[appId]);
}

/// One synced domain override in `NetworkPolicy.allowed_hosts`.
class AllowedHostRow {
  const AllowedHostRow({
    required this.host,
    this.appId = '',
    this.appLabel = '',
    this.appImage,
  });

  final String host;
  final String appId;
  final String appLabel;
  final Uint8List? appImage;

  bool get anyApp => appId.isEmpty;
}

/// One `(host, appId)` decision emitted when the user taps Allow.
class AllowHostSelection {
  const AllowHostSelection({required this.host, this.appId = ''});

  final String host;

  /// Empty means allow from any app; non-empty restricts to that app package.
  final String appId;
}

class UpstreamRow {
  const UpstreamRow({
    required this.id,
    required this.name,
    required this.endpoint,
    required this.active,
    this.protocol = UpstreamProtocol.unspecified,
    this.link = UpstreamLink.unspecified,
    this.statusLabel = '',
    this.ready = true,
  });

  final String id;
  final String name;
  final String endpoint;
  final bool active;

  /// Blank until the caller knows the protocol. The screen does not guess.
  final UpstreamProtocol protocol;

  /// Blank until the caller knows the link. Selected is not Connected.
  final UpstreamLink link;

  /// Optional live status note (e.g. `'Bootstrapping 42%'` or `'Ready'` for Tor).
  final String statusLabel;

  /// False while an upstream (such as Tor) is still bootstrapping and cannot activate yet.
  final bool ready;
}

class UpstreamListView {
  const UpstreamListView({
    required this.tunnels,
    this.noUpstreamActive = false,
    this.vpnRunning = false,
    this.torStatus = '',
  });

  final List<UpstreamRow> tunnels;
  final bool noUpstreamActive;
  final bool vpnRunning;
  final String torStatus;
}

/// `route` is `tunnel` (through), `excluded` (bypass), or `included`
/// (include only). A blocked uid is a separate drop, not one of these.
class SplitApp {
  const SplitApp({
    required this.packageName,
    required this.label,
    required this.route,
    this.image,
  });

  final String packageName;
  final String label;
  final String route;
  final Uint8List? image;
}

class HopStop {
  const HopStop({
    required this.id,
    required this.name,
    this.protocol = UpstreamProtocol.unspecified,
  });

  final String id;
  final String name;
  final UpstreamProtocol protocol;
}

class TunnelSettingsView {
  const TunnelSettingsView({
    required this.apps,
    required this.domainAllow,
    required this.domains,
    required this.lanBypass,
    required this.hops,
    required this.onDemand,
    required this.ssids,
    this.vpnMode = 'full',
    this.appsNote,
    this.power,
    this.lockdownLabel,
    this.availableHops = const [],
    this.torStatus = '',
  });

  /// Null hides the Turn on / Turn off footer.
  final VpnPower? power;

  final List<SplitApp> apps;
  final String? appsNote;
  final bool domainAllow;
  final List<String> domains;
  final bool lanBypass;
  final List<HopStop> hops;
  final List<UpstreamRow> availableHops;
  final String torStatus;
  final String onDemand;
  final List<String> ssids;

  /// `full` or `dns`. This is the chosen policy, not the degraded health mode.
  final String vpnMode;

  /// Null when the client state did not include lockdown. Not a guess.
  final String? lockdownLabel;
}
