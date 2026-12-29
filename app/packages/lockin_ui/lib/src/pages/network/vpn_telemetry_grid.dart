import 'package:flutter/material.dart';

import '../../colors.dart';
import '../../lockin_card.dart';
import '../../type.dart';
import 'network_views.dart';

/// Route path visualization plus a compact 2x2 diagnostics grid.
class VpnTelemetryGrid extends StatelessWidget {
  const VpnTelemetryGrid({
    super.key,
    required this.view,
    this.isDesktop = false,
    this.onTapMode,
  });

  final NetworkHomeView view;
  final bool isDesktop;
  final VoidCallback? onTapMode;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final routeNodes = _routeNodes(view);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        if (routeNodes.isNotEmpty) ...[
          _RoutePathStrip(nodes: routeNodes, active: view.power.running),
          const SizedBox(height: LockinSpace.sm),
        ],
        Row(
          children: [
            Expanded(
              child: _MetricCell(
                icon: Icons.tune_rounded,
                label: 'Mode',
                value: view.modeLabel,
                tone: _modeTone(view.modeLabel),
                onTap: onTapMode,
              ),
            ),
            const SizedBox(width: LockinSpace.sm),
            Expanded(
              child: _MetricCell(
                icon: Icons.sync_alt_rounded,
                label: 'Peer',
                value: view.peer,
                tone: _peerTone(view.peer),
              ),
            ),
          ],
        ),
        const SizedBox(height: LockinSpace.sm),
        Row(
          children: [
            Expanded(
              child: _MetricCell(
                icon: Icons.dns_outlined,
                label: 'DNS',
                value: view.dns,
                tone: _dnsTone(view.dns),
              ),
            ),
            const SizedBox(width: LockinSpace.sm),
            Expanded(
              child: _MetricCell(
                icon: Icons.lock_outline_rounded,
                label: 'Lockdown',
                value: view.lockdownLabel,
                tone: _lockdownTone(view.lockdownLabel),
              ),
            ),
          ],
        ),
        if (view.degradedReason.isNotEmpty) ...[
          const SizedBox(height: LockinSpace.sm),
          LockinCard(
            color: palette.tint(palette.danger, 0.08),
            borderColor: palette.danger.withValues(alpha: 0.35),
            padding: const EdgeInsets.symmetric(horizontal: 14, vertical: 12),
            child: Row(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Icon(
                  Icons.error_outline_rounded,
                  size: 18,
                  color: palette.danger,
                ),
                const SizedBox(width: 10),
                Expanded(
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      Text(
                        'Degraded',
                        style: LockinType.title(palette)
                            .copyWith(fontSize: 14, color: palette.danger),
                      ),
                      const SizedBox(height: 2),
                      Text(
                        _sentence(view.degradedReason),
                        style: LockinType.small(palette),
                      ),
                    ],
                  ),
                ),
              ],
            ),
          ),
        ],
      ],
    );
  }

  List<_RouteNode> _routeNodes(NetworkHomeView view) {
    if (!view.power.running && view.hops.isEmpty && view.activeName.isEmpty) {
      return const [];
    }
    final nodes = <_RouteNode>[
      _RouteNode(
        label: isDesktop ? 'Computer' : 'Device',
        icon: isDesktop ? Icons.computer_rounded : Icons.smartphone_rounded,
      ),
      _RouteNode(
        label: 'Filter',
        icon: Icons.policy_outlined,
        tone: view.power.running ? LockinTone.accent : LockinTone.neutral,
      ),
    ];
    if (view.coexistMode && view.coexistOtherVpnIface.isNotEmpty) {
      nodes.add(
        _RouteNode(
          label: view.coexistOtherVpnIface,
          icon: Icons.layers_outlined,
          tone: view.power.running ? LockinTone.ok : LockinTone.neutral,
        ),
      );
    } else if (view.hops.isNotEmpty) {
      for (final hop in view.hops) {
        nodes.add(
          _RouteNode(
            label: hop,
            icon: Icons.vpn_lock_outlined,
            tone: view.power.running ? view.tone : LockinTone.neutral,
          ),
        );
      }
    } else if (view.activeName.isNotEmpty &&
        view.upstreamLabel != 'Disconnected') {
      nodes.add(
        _RouteNode(
          label: view.activeName,
          icon: Icons.vpn_lock_outlined,
          tone: view.power.running ? view.tone : LockinTone.neutral,
        ),
      );
    } else {
      nodes.add(
        _RouteNode(
          label: 'Direct',
          icon: Icons.public_rounded,
          tone: view.power.running ? LockinTone.info : LockinTone.neutral,
        ),
      );
    }
    return nodes;
  }

  LockinTone _modeTone(String value) {
    if (value == 'Full VPN') return LockinTone.accent;
    if (value == 'DNS only') return LockinTone.info;
    return LockinTone.neutral;
  }

  LockinTone _peerTone(String value) {
    if (value == 'Peer contacted') return LockinTone.ok;
    if (value == 'Lost') return LockinTone.danger;
    return LockinTone.neutral;
  }

  LockinTone _dnsTone(String value) {
    if (value == 'DNS ready') return LockinTone.ok;
    if (value == 'DNS unavailable') return LockinTone.danger;
    return LockinTone.neutral;
  }

  LockinTone _lockdownTone(String value) {
    if (value == 'On') return LockinTone.ok;
    return LockinTone.neutral;
  }
}

class _RouteNode {
  const _RouteNode({
    required this.label,
    required this.icon,
    this.tone = LockinTone.neutral,
  });

  final String label;
  final IconData icon;
  final LockinTone tone;
}

class _RoutePathStrip extends StatelessWidget {
  const _RoutePathStrip({required this.nodes, required this.active});

  final List<_RouteNode> nodes;
  final bool active;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    return LockinCard(
      padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 9),
      child: Wrap(
        spacing: 4,
        runSpacing: 6,
        crossAxisAlignment: WrapCrossAlignment.center,
        children: [
          for (var i = 0; i < nodes.length; i++) ...[
            if (i > 0)
              Icon(
                Icons.arrow_forward_rounded,
                size: 13,
                color: active
                    ? palette.muted
                    : palette.faint.withValues(alpha: 0.6),
              ),
            _RouteChip(node: nodes[i]),
          ],
        ],
      ),
    );
  }
}

class _RouteChip extends StatelessWidget {
  const _RouteChip({required this.node});

  final _RouteNode node;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final color = node.tone == LockinTone.neutral
        ? palette.muted
        : palette.tone(node.tone);
    final bg = node.tone == LockinTone.neutral
        ? palette.surfaceHigh
        : color.withValues(alpha: 0.14);
    return Container(
      padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 5),
      decoration: BoxDecoration(
        color: bg,
        borderRadius: BorderRadius.circular(LockinRadius.pill),
        border: Border.all(
          color: node.tone == LockinTone.neutral
              ? palette.line
              : color.withValues(alpha: 0.30),
        ),
      ),
      child: Row(
        mainAxisSize: MainAxisSize.min,
        children: [
          Icon(node.icon, size: 12, color: color),
          const SizedBox(width: 4),
          ConstrainedBox(
            constraints: const BoxConstraints(maxWidth: 132),
            child: Text(
              node.label,
              maxLines: 1,
              overflow: TextOverflow.ellipsis,
              style: LockinType.small(palette).copyWith(
                fontSize: 11.5,
                fontWeight: FontWeight.w600,
                color: node.tone == LockinTone.neutral ? palette.text : color,
              ),
            ),
          ),
        ],
      ),
    );
  }
}

class _MetricCell extends StatelessWidget {
  const _MetricCell({
    required this.icon,
    required this.label,
    required this.value,
    required this.tone,
    this.onTap,
  });

  final IconData icon;
  final String label;
  final String value;
  final LockinTone tone;
  final VoidCallback? onTap;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final dotColor = palette.tone(tone);
    final quiet = value == 'Unknown' || value == 'Off' || value == 'None';
    return LockinCard(
      onTap: onTap,
      padding: const EdgeInsets.symmetric(horizontal: 14, vertical: 12),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Row(
            children: [
              Icon(icon, size: 14, color: palette.faint),
              const SizedBox(width: 6),
              Expanded(
                child: Text(
                  label,
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: LockinType.small(palette)
                      .copyWith(fontSize: 12, color: palette.muted),
                ),
              ),
              Container(
                width: 7,
                height: 7,
                decoration: BoxDecoration(
                  color: quiet ? palette.faint : dotColor,
                  shape: BoxShape.circle,
                ),
              ),
            ],
          ),
          const SizedBox(height: 8),
          Text(
            value,
            maxLines: 1,
            overflow: TextOverflow.ellipsis,
            style: LockinType.title(palette).copyWith(
              fontSize: 14,
              color: quiet ? palette.muted : palette.text,
            ),
          ),
        ],
      ),
    );
  }
}

String _sentence(String text) {
  if (text.isEmpty) return text;
  final lead = text[0].toUpperCase();
  if (lead == text[0]) return text;
  return lead + text.substring(1);
}
