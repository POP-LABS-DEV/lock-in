import 'package:flutter/material.dart';

import '../../colors.dart';
import '../../type.dart';
import 'network_badges.dart';
import 'network_views.dart';

/// Compact horizontal server rail for one-tap upstream switching on VPN home.
class VpnQuickServers extends StatelessWidget {
  const VpnQuickServers({
    super.key,
    required this.tunnels,
    required this.directActive,
    this.onSwitch,
    this.onDirect,
    this.onManage,
  });

  final List<UpstreamRow> tunnels;
  final bool directActive;
  final ValueChanged<String>? onSwitch;
  final VoidCallback? onDirect;
  final VoidCallback? onManage;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Padding(
          padding: const EdgeInsets.only(left: 4, bottom: 8),
          child: Row(
            children: [
              Text('QUICK SWITCH', style: LockinType.caption(palette)),
              const Spacer(),
              if (onManage != null)
                GestureDetector(
                  onTap: onManage,
                  child: Text(
                    'All (${tunnels.length})',
                    style: LockinType.small(palette).copyWith(
                      color: palette.accent,
                      fontWeight: FontWeight.w600,
                      fontSize: 12,
                    ),
                  ),
                ),
            ],
          ),
        ),
        SizedBox(
          height: 58,
          child: ListView(
            scrollDirection: Axis.horizontal,
            children: [
              _ServerPill(
                label: 'Direct',
                sublabel: 'Filter only',
                icon: Icons.public_rounded,
                active: directActive,
                connected: false,
                onTap: directActive ? null : onDirect,
              ),
              for (final tunnel in tunnels) ...[
                const SizedBox(width: 8),
                _ServerPill(
                  label: tunnel.name,
                  sublabel: tunnel.statusLabel.isNotEmpty
                      ? tunnel.statusLabel
                      : _shortProtocol(tunnel.protocol),
                  icon: protocolIcon(tunnel.protocol),
                  active: tunnel.active,
                  connected: tunnel.link == UpstreamLink.connected,
                  onTap: tunnel.active || !tunnel.ready
                      ? null
                      : (onSwitch == null ? null : () => onSwitch!(tunnel.id)),
                ),
              ],
            ],
          ),
        ),
      ],
    );
  }

  String _shortProtocol(UpstreamProtocol protocol) {
    return switch (protocol) {
      UpstreamProtocol.wireGuard => 'WG',
      UpstreamProtocol.openVpn => 'OVPN',
      UpstreamProtocol.tor => 'Tor',
      UpstreamProtocol.unspecified => 'Tunnel',
    };
  }
}

class _ServerPill extends StatelessWidget {
  const _ServerPill({
    required this.label,
    required this.sublabel,
    required this.icon,
    required this.active,
    required this.connected,
    this.onTap,
  });

  final String label;
  final String sublabel;
  final IconData icon;
  final bool active;
  final bool connected;
  final VoidCallback? onTap;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final highlight = connected ? palette.ok : palette.accent;
    return Material(
      color: active ? palette.tint(highlight, 0.13) : palette.surface,
      shape: RoundedRectangleBorder(
        borderRadius: BorderRadius.circular(LockinRadius.control),
        side: BorderSide(
          color: active ? highlight.withValues(alpha: 0.55) : palette.line,
          width: active ? 1.2 : 1,
        ),
      ),
      clipBehavior: Clip.antiAlias,
      child: InkWell(
        onTap: onTap,
        child: Padding(
          padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 8),
          child: Row(
            mainAxisSize: MainAxisSize.min,
            children: [
              Container(
                width: 30,
                height: 30,
                decoration: BoxDecoration(
                  color: active
                      ? highlight.withValues(alpha: 0.18)
                      : palette.surfaceHigh,
                  borderRadius: BorderRadius.circular(10),
                ),
                child: Icon(
                  icon,
                  size: 16,
                  color: active ? highlight : palette.muted,
                ),
              ),
              const SizedBox(width: 10),
              ConstrainedBox(
                constraints: const BoxConstraints(maxWidth: 132),
                child: Column(
                  mainAxisAlignment: MainAxisAlignment.center,
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Row(
                      mainAxisSize: MainAxisSize.min,
                      children: [
                        if (active) ...[
                          Container(
                            width: 6,
                            height: 6,
                            decoration: BoxDecoration(
                              color: highlight,
                              shape: BoxShape.circle,
                            ),
                          ),
                          const SizedBox(width: 5),
                        ],
                        Flexible(
                          child: Text(
                            label,
                            maxLines: 1,
                            overflow: TextOverflow.ellipsis,
                            style: LockinType.title(palette).copyWith(
                              fontSize: 13,
                              color: active ? palette.text : palette.muted,
                            ),
                          ),
                        ),
                      ],
                    ),
                    Text(
                      sublabel,
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                      style: LockinType.caption(palette)
                          .copyWith(fontSize: 10, letterSpacing: 0.4),
                    ),
                  ],
                ),
              ),
            ],
          ),
        ),
      ),
    );
  }
}
