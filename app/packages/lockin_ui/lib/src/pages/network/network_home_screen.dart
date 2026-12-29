import 'package:flutter/material.dart';

import '../../colors.dart';
import '../../lockin_group.dart';
import '../../lockin_list.dart';
import '../../lockin_pill.dart';
import '../../lockin_scaffold.dart';
import '../../lockin_switch.dart';
import '../../notice_banner.dart';
import '../../section_label.dart';
import 'network_views.dart';
import 'vpn_connection_hero.dart';
import 'vpn_quick_servers.dart';
import 'vpn_telemetry_grid.dart';
import 'vpn_traffic_card.dart';

class NetworkHomeScreen extends StatelessWidget {
  const NetworkHomeScreen({
    super.key,
    required this.view,
    this.notice,
    this.connectingVpn = false,
    this.onBack,
    this.onUpstreams,
    this.onTunnel,
    this.onTor,
    this.onBlockedRequests,
    this.onTurnOn,
    this.onTurnOff,
    this.forceSlot = false,
    this.onForceSlot,
    this.isDesktop = false,
    this.showLinuxGuards,
    this.showForceVpnSlot,
    this.coexist = false,
    this.onCoexist,
    this.blockBrowserVpn = false,
    this.onBlockBrowserVpn,
    this.onSwitchUpstream,
    this.onSelectDirect,
    this.onDiagnostics,
    this.tailsocksInstalled,
  });

  final NetworkHomeView view;
  final String? notice;

  /// Full VPN is selected and the handshake is not live yet.
  final bool connectingVpn;
  final VoidCallback? onBack;
  final VoidCallback? onUpstreams;
  final VoidCallback? onTunnel;
  final VoidCallback? onTor;
  final VoidCallback? onBlockedRequests;
  final VoidCallback? onTurnOn;
  final VoidCallback? onTurnOff;
  final bool forceSlot;
  final ValueChanged<bool>? onForceSlot;
  final bool isDesktop;

  /// Linux coexist and Tailscale rows. Defaults to [isDesktop].
  final bool? showLinuxGuards;

  /// Android VPN-slot takeover. Defaults to `!isDesktop`.
  final bool? showForceVpnSlot;
  final bool coexist;
  final ValueChanged<bool>? onCoexist;
  final bool blockBrowserVpn;
  final ValueChanged<bool>? onBlockBrowserVpn;
  final ValueChanged<String>? onSwitchUpstream;
  final VoidCallback? onSelectDirect;
  final VoidCallback? onDiagnostics;

  /// When set, this replaces [NetworkHomeView.showTailsocks].
  /// The app passes whether the TailSocks package is installed.
  final bool? tailsocksInstalled;

  @override
  Widget build(BuildContext context) {
    final serviceNote = view.serviceNote;
    final tunnelBadge = _tunnelBadge(view);
    final serverCount = view.tunnels.length;
    final showTailsocks = tailsocksInstalled ?? view.showTailsocks;
    final linuxGuards = showLinuxGuards ?? isDesktop;
    final forceVpnSlot = showForceVpnSlot ?? !isDesktop;
    return LockinScaffold(
      title: 'Network',
      onBack: onBack,
      body: LockinList(
        children: [
          VpnConnectionHero(
            view: view,
            onUpstreams: onUpstreams,
            onTurnOn: onTurnOn,
            onTurnOff: onTurnOff,
          ),
          if (connectingVpn)
            const NoticeBanner(
              message: 'Connecting VPN…',
              tone: NoticeTone.info,
            ),
          if (view.coexistFallbackDnsGuard)
            NoticeBanner(
              message: view.coexistOtherVpnIface.isNotEmpty
                  ? 'Coexist DNS Guard active: ${view.coexistOtherVpnIface} blocked lockin0. DNS & DoH filtering stay enforced.'
                  : 'Coexist DNS Guard active. DNS & DoH filtering stay enforced.',
              tone: NoticeTone.warning,
            ),
          if (serviceNote.isNotEmpty)
            NoticeBanner(message: serviceNote, tone: NoticeTone.warning),
          if (!isDesktop && view.privateDnsDegraded)
            const NoticeBanner(
              message: 'Private DNS is on. Lock-In can only see DNS.',
              tone: NoticeTone.warning,
            ),
          if (notice != null)
            NoticeBanner(message: notice!, tone: NoticeTone.info),
          if (view.tunnels.isNotEmpty)
            VpnQuickServers(
              tunnels: view.tunnels,
              directActive: !view.up,
              onSwitch: onSwitchUpstream,
              onDirect: onSelectDirect,
              onManage: onUpstreams,
            ),
          const SectionLabel(text: 'Connection'),
          VpnTelemetryGrid(
            view: view,
            isDesktop: isDesktop,
            onTapMode: onTunnel,
          ),
          const SectionLabel(text: 'Routing & Guard'),
          LockinGroup(
            children: [
              if (linuxGuards) ...[
                GroupRow(
                  icon: Icons.layers_outlined,
                  tone: coexist
                      ? (view.coexistFallbackDnsGuard
                            ? LockinTone.accent
                            : LockinTone.ok)
                      : LockinTone.accent,
                  title: 'Coexist with other VPN',
                  subtitle: _coexistSubtitle(view, coexist),
                  trailing: LockinSwitch(value: coexist, onChanged: onCoexist),
                ),
                GroupRow(
                  icon: Icons.hub_outlined,
                  tone: LockinTone.info,
                  title: 'Tailscale',
                  value: view.coexistOtherVpnIface == 'tailscale0'
                      ? 'Exit node detected'
                      : 'Coexisting',
                  subtitle: 'tailscale0 & 100.64.0.0/10 pass through cleanly.',
                ),
              ] else if (forceVpnSlot) ...[
                GroupRow(
                  icon: Icons.vpn_lock_outlined,
                  tone: forceSlot ? LockinTone.ok : LockinTone.accent,
                  title: 'Force the VPN slot',
                  subtitle: "Take Android's VPN from other apps and keep it.",
                  trailing: LockinSwitch(
                    value: forceSlot,
                    onChanged: onForceSlot,
                  ),
                ),
                if (showTailsocks)
                  GroupRow(
                    icon: Icons.hub_outlined,
                    tone: view.tailsocksLabel == 'Excepted'
                        ? LockinTone.info
                        : LockinTone.neutral,
                    title: 'TailSocks',
                    value: view.tailsocksLabel,
                    subtitle: view.tailsocksLabel == 'Excepted'
                        ? 'Userspace path on this phone. Not the Tailscale VPN.'
                        : null,
                  ),
              ],
              GroupRow(
                icon: Icons.extension_off_outlined,
                tone: blockBrowserVpn ? LockinTone.ok : LockinTone.accent,
                title: 'Block Browser VPN Extensions',
                subtitle: blockBrowserVpn
                    ? 'Browser VPN and proxy add-ons are blocked.'
                    : 'Browser VPN add-ons can stay on.',
                trailing: LockinSwitch(
                  value: blockBrowserVpn,
                  onChanged: onBlockBrowserVpn,
                ),
              ),
            ],
          ),
          const SectionLabel(text: 'Configuration'),
          LockinGroup(
            children: [
              GroupRow(
                icon: Icons.dns_outlined,
                title: 'Upstreams',
                subtitle: 'Import or switch a tunnel',
                trailing: serverCount > 0
                    ? _PillWithChevron(
                        label: serverCount == 1
                            ? '1 server'
                            : '$serverCount servers',
                        tone: LockinTone.neutral,
                      )
                    : null,
                chevron: serverCount == 0,
                onTap: onUpstreams,
              ),
              GroupRow(
                icon: Icons.alt_route_outlined,
                title: 'Tunnel',
                subtitle: 'Apps, domains, and on demand',
                trailing: tunnelBadge == null
                    ? null
                    : _PillWithChevron(
                        label: tunnelBadge,
                        tone: LockinTone.info,
                      ),
                chevron: tunnelBadge == null,
                onTap: onTunnel,
              ),
              if (onBlockedRequests != null)
                GroupRow(
                  icon: Icons.history_rounded,
                  tone: LockinTone.neutral,
                  title: 'Blocked Requests',
                  subtitle: view.allowedHostCount > 0
                      ? 'Blocks & failures · ${view.allowedHostCount} allowed'
                      : 'Review blocks and connection failures',
                  trailing: view.blockedCount > 0
                      ? _PillWithChevron(
                          label: view.blockedCount == 1
                              ? '1 entry'
                              : '${view.blockedCount} entries',
                          tone: LockinTone.info,
                        )
                      : null,
                  chevron: view.blockedCount == 0,
                  onTap: onBlockedRequests,
                ),
              if (onTor != null)
                GroupRow(
                  icon: Icons.hub_outlined,
                  tone: view.torStatus == 'ready'
                      ? LockinTone.ok
                      : (view.torStatus.startsWith('bootstrapping:')
                            ? LockinTone.info
                            : LockinTone.neutral),
                  title: 'Tor',
                  subtitle: _torSubtitle(view.torStatus),
                  trailing: _torBadge(view.torStatus),
                  chevron: _torBadge(view.torStatus) == null,
                  onTap: onTor,
                ),
            ],
          ),
          SectionLabel(
            text: 'Traffic',
            trailing: view.traffic.isEmpty
                ? null
                : '${view.traffic.length} ${view.traffic.length == 1 ? 'app' : 'apps'}',
          ),
          LockinGroup(
            children: [
              GroupRow(
                icon: Icons.speed_rounded,
                tone: LockinTone.accent,
                title: 'Speed Test',
                subtitle: 'Latency, throughput, and what is failing',
                chevron: true,
                onTap: onDiagnostics,
              ),
            ],
          ),
          VpnTrafficCard(
            rows: view.traffic,
            totalAllowed: view.totalAllowed,
            totalDropped: view.totalDropped,
            totalAllowedBytes: view.totalAllowedBytes,
            totalDroppedBytes: view.totalDroppedBytes,
          ),
        ],
      ),
    );
  }

  String? _tunnelBadge(NetworkHomeView view) {
    if (view.hops.length >= 2) return '${view.hops.length} hops';
    if (view.splitSummary.isNotEmpty) return view.splitSummary;
    if (view.domainAllowCount > 0) return '${view.domainAllowCount} domains';
    if (view.onDemandLabel.isNotEmpty && view.onDemandLabel != 'Always') {
      return view.onDemandLabel;
    }
    if (view.lanBypass) return 'LAN bypass';
    return null;
  }

  String _coexistSubtitle(NetworkHomeView view, bool coexistOn) {
    if (coexistOn && view.coexistFallbackDnsGuard) {
      return view.coexistOtherVpnIface.isNotEmpty
          ? 'DNS Guard fallback active alongside ${view.coexistOtherVpnIface}.'
          : 'DNS Guard fallback active.';
    }
    if (coexistOn && view.coexistOtherVpnIface.isNotEmpty) {
      return 'Layer-1 filtering active, passing through to ${view.coexistOtherVpnIface}.';
    }
    if (view.coexistOtherVpnIface.isNotEmpty) {
      return 'Detected ${view.coexistOtherVpnIface}. Filter first, then pass through.';
    }
    return 'Filter at Layer 1 first, then pass allowed traffic to any other VPN.';
  }

  String _torSubtitle(String status) {
    if (status == 'ready') return 'Ready to select in Upstreams or Multi-Hop';
    if (status.startsWith('bootstrapping:')) {
      return 'Bootstrapping ${status.substring('bootstrapping:'.length)}%';
    }
    if (status == 'dormant') return 'Dormant · wakes on activity';
    if (status == 'failed') return 'Bootstrap failed · check bridges';
    return 'Configure built-in Tor upstream & bridges';
  }

  Widget? _torBadge(String status) {
    if (status == 'ready') {
      return const _PillWithChevron(label: 'Ready', tone: LockinTone.ok);
    }
    if (status.startsWith('bootstrapping:')) {
      final pct = status.substring('bootstrapping:'.length);
      return _PillWithChevron(label: '$pct%', tone: LockinTone.info);
    }
    if (status == 'failed') {
      return const _PillWithChevron(label: 'Failed', tone: LockinTone.danger);
    }
    return null;
  }
}

class _PillWithChevron extends StatelessWidget {
  const _PillWithChevron({required this.label, required this.tone});

  final String label;
  final LockinTone tone;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    return Row(
      mainAxisSize: MainAxisSize.min,
      children: [
        LockinPill(label: label, tone: tone),
        const SizedBox(width: 6),
        Icon(Icons.chevron_right_rounded, size: 18, color: palette.faint),
      ],
    );
  }
}
