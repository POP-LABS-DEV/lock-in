import 'package:flutter/material.dart';

import '../../colors.dart';
import '../../icon_badge.dart';
import '../../lockin_card.dart';
import '../../lockin_pill.dart';
import '../../type.dart';
import 'network_badges.dart';
import 'network_views.dart';

/// Two-card VPN mode selector (Full VPN vs DNS only).
class VpnModeSelector extends StatelessWidget {
  const VpnModeSelector({super.key, required this.selected, this.onChanged});

  final String selected;
  final ValueChanged<String>? onChanged;

  @override
  Widget build(BuildContext context) {
    return IntrinsicHeight(
      child: Row(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Expanded(
            child: _ModeOptionCard(
              icon: Icons.vpn_lock_rounded,
              title: 'Full VPN',
              subtitle: 'Encrypt and filter all traffic',
              selected: selected != 'dns',
              tone: LockinTone.accent,
              onTap: onChanged == null ? null : () => onChanged!('full'),
            ),
          ),
          const SizedBox(width: LockinSpace.sm),
          Expanded(
            child: _ModeOptionCard(
              icon: Icons.dns_outlined,
              title: 'DNS only',
              subtitle: 'Filter DNS lookups without a tunnel',
              selected: selected == 'dns',
              tone: LockinTone.info,
              onTap: onChanged == null ? null : () => onChanged!('dns'),
            ),
          ),
        ],
      ),
    );
  }
}

class _ModeOptionCard extends StatelessWidget {
  const _ModeOptionCard({
    required this.icon,
    required this.title,
    required this.subtitle,
    required this.selected,
    required this.tone,
    this.onTap,
  });

  final IconData icon;
  final String title;
  final String subtitle;
  final bool selected;
  final LockinTone tone;
  final VoidCallback? onTap;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final accent = palette.tone(tone);
    return LockinCard(
      onTap: onTap,
      selected: selected,
      glow: selected ? accent : null,
      borderColor: selected ? accent.withValues(alpha: 0.55) : null,
      padding: const EdgeInsets.all(14),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Row(
            children: [
              IconBadge(
                icon: icon,
                tone: selected ? tone : LockinTone.neutral,
                tinted: selected,
                size: 34,
              ),
              const Spacer(),
              Container(
                width: 18,
                height: 18,
                decoration: BoxDecoration(
                  shape: BoxShape.circle,
                  border: Border.all(
                    color: selected ? accent : palette.faint,
                    width: selected ? 5 : 1.5,
                  ),
                ),
              ),
            ],
          ),
          const SizedBox(height: 12),
          Text(title, style: LockinType.title(palette).copyWith(fontSize: 15)),
          const SizedBox(height: 3),
          Text(subtitle, style: LockinType.small(palette)),
        ],
      ),
    );
  }
}

/// Visual vertical multi-hop chain builder supporting add, reorder, remove, and clear.
class VpnHopChainCard extends StatelessWidget {
  const VpnHopChainCard({
    super.key,
    required this.hops,
    this.availableHops = const [],
    this.isDesktop = false,
    this.onMoveHop,
    this.onAddHop,
    this.onRemoveHop,
    this.onClearHops,
  });

  final List<HopStop> hops;
  final List<UpstreamRow> availableHops;
  final bool isDesktop;
  final ValueChanged<int>? onMoveHop;
  final ValueChanged<String>? onAddHop;
  final ValueChanged<int>? onRemoveHop;
  final VoidCallback? onClearHops;

  static const int _maxHops = 3;

  bool get _canAddMore =>
      onAddHop != null && hops.length < _maxHops && availableHops.length >= 2;

  /// Explains why [candidate] cannot be appended as the next hop in Entry -> Exit order,
  /// or returns null if valid for `lockin-netcore::Session::set_hops`.
  static String? hopAppendBlockReason(
    List<HopStop> current,
    UpstreamRow candidate,
  ) {
    if (current.any((h) => h.id == candidate.id)) {
      return 'Already in chain';
    }
    if (candidate.protocol == UpstreamProtocol.tor && !candidate.ready) {
      return candidate.statusLabel.isNotEmpty
          ? candidate.statusLabel
          : 'Tor is not ready';
    }
    // In Entry -> Exit order, Tor rides over an inner WG/OVPN hop (outer-first in core).
    // Therefore Tor cannot be the first (entry) hop and nothing can be appended after Tor.
    if (current.isEmpty && candidate.protocol == UpstreamProtocol.tor) {
      return 'Pick a WireGuard or OpenVPN entry hop first';
    }
    if (current.isNotEmpty && current.last.protocol == UpstreamProtocol.tor) {
      return 'Tor must stay the exit hop';
    }
    return null;
  }

  void _openHopPicker(BuildContext context) {
    final palette = LockinPalette.of(context);
    showModalBottomSheet<void>(
      context: context,
      backgroundColor: palette.surface,
      shape: const RoundedRectangleBorder(
        borderRadius: BorderRadius.vertical(
          top: Radius.circular(LockinRadius.card),
        ),
      ),
      builder: (sheet) {
        return SafeArea(
          child: Padding(
            padding: const EdgeInsets.fromLTRB(18, 16, 18, 20),
            child: Column(
              mainAxisSize: MainAxisSize.min,
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                Row(
                  children: [
                    Text(
                      hops.isEmpty ? 'Select entry hop' : 'Add next hop',
                      style: LockinType.title(palette).copyWith(fontSize: 16),
                    ),
                    const Spacer(),
                    IconButton(
                      icon: Icon(Icons.close_rounded, color: palette.muted),
                      onPressed: () => Navigator.of(sheet).pop(),
                    ),
                  ],
                ),
                Text(
                  'Traffic flows Entry to Exit (up to 3 hops). WireGuard, OpenVPN, and Tor (as exit hop) are supported.',
                  style: LockinType.small(palette),
                ),
                const SizedBox(height: 12),
                Flexible(
                  child: ListView.separated(
                    shrinkWrap: true,
                    itemCount: availableHops.length,
                    separatorBuilder: (_, _) => const SizedBox(height: 8),
                    itemBuilder: (_, index) {
                      final candidate = availableHops[index];
                      final reason = hopAppendBlockReason(hops, candidate);
                      final enabled = reason == null;
                      return Material(
                        color: enabled
                            ? palette.background.withValues(alpha: 0.65)
                            : palette.background.withValues(alpha: 0.25),
                        shape: RoundedRectangleBorder(
                          borderRadius: BorderRadius.circular(
                            LockinRadius.control,
                          ),
                          side: BorderSide(color: palette.line),
                        ),
                        clipBehavior: Clip.antiAlias,
                        child: InkWell(
                          onTap: !enabled
                              ? null
                              : () {
                                  Navigator.of(sheet).pop();
                                  onAddHop?.call(candidate.id);
                                },
                          child: Padding(
                            padding: const EdgeInsets.symmetric(
                              horizontal: 12,
                              vertical: 11,
                            ),
                            child: Row(
                              children: [
                                IconBadge(
                                  icon: protocolIcon(candidate.protocol),
                                  tone: enabled
                                      ? protocolTone(candidate.protocol)
                                      : LockinTone.neutral,
                                  tinted: enabled,
                                  size: 34,
                                ),
                                const SizedBox(width: 10),
                                Expanded(
                                  child: Column(
                                    crossAxisAlignment:
                                        CrossAxisAlignment.start,
                                    children: [
                                      Text(
                                        candidate.name,
                                        maxLines: 1,
                                        overflow: TextOverflow.ellipsis,
                                        style: LockinType.title(palette)
                                            .copyWith(
                                              fontSize: 14,
                                              color: enabled
                                                  ? palette.text
                                                  : palette.faint,
                                            ),
                                      ),
                                      const SizedBox(height: 2),
                                      Text(
                                        reason ??
                                            (candidate.endpoint.isEmpty
                                                ? candidate.id
                                                : candidate.endpoint),
                                        maxLines: 1,
                                        overflow: TextOverflow.ellipsis,
                                        style: LockinType.small(palette)
                                            .copyWith(
                                              fontSize: 12,
                                              color: enabled
                                                  ? palette.muted
                                                  : palette.faint,
                                            ),
                                      ),
                                    ],
                                  ),
                                ),
                                if (candidate.protocol !=
                                    UpstreamProtocol.unspecified)
                                  ProtocolBadge(protocol: candidate.protocol),
                              ],
                            ),
                          ),
                        ),
                      );
                    },
                  ),
                ),
              ],
            ),
          ),
        );
      },
    );
  }

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    if (hops.isEmpty) {
      return LockinCard(
        padding: const EdgeInsets.symmetric(horizontal: 16, vertical: 15),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            Row(
              children: [
                const IconBadge(
                  icon: Icons.alt_route_rounded,
                  tone: LockinTone.neutral,
                  size: 36,
                ),
                const SizedBox(width: 12),
                Expanded(
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      Text(
                        'Single hop',
                        style: LockinType.title(palette).copyWith(fontSize: 14),
                      ),
                      const SizedBox(height: 2),
                      Text(
                        availableHops.length >= 2
                            ? 'Chain 2 or 3 upstreams (WireGuard, OpenVPN, or Tor exit).'
                            : 'Import at least 2 upstreams to build a multi-hop chain.',
                        style: LockinType.small(palette),
                      ),
                    ],
                  ),
                ),
              ],
            ),
            if (_canAddMore) ...[
              const SizedBox(height: 12),
              _ChainActionRow(
                onAdd: () => _openHopPicker(context),
                addLabel: 'Build multi-hop chain',
              ),
            ],
          ],
        ),
      );
    }

    return LockinCard(
      padding: const EdgeInsets.all(14),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          _EndpointNode(
            icon: isDesktop ? Icons.computer_rounded : Icons.smartphone_rounded,
            label: isDesktop ? 'This Computer' : 'This Device',
            tag: 'Origin',
          ),
          _ChainConnector(color: palette.info),
          const _EndpointNode(
            icon: Icons.shield_outlined,
            label: 'Lock-In Filter',
            tag: 'Layer 1',
            tone: LockinTone.info,
          ),
          for (var i = 0; i < hops.length; i++) ...[
            _ChainConnector(color: palette.accent),
            _HopNodeTile(
              index: i,
              hop: hops[i],
              isLast: i == hops.length - 1,
              canReorder: onMoveHop != null && hops.length > 1,
              onTap: onMoveHop == null ? null : () => onMoveHop!(i),
              onRemove: onRemoveHop == null ? null : () => onRemoveHop!(i),
            ),
          ],
          _ChainConnector(color: palette.ok),
          const _EndpointNode(
            icon: Icons.public_rounded,
            label: 'Internet',
            tag: 'Exit',
            tone: LockinTone.ok,
          ),
          if (onMoveHop != null && hops.length > 1) ...[
            const SizedBox(height: 10),
            Text(
              'Tap a hop to rotate its position in the chain.',
              style: LockinType.small(palette)
                  .copyWith(fontSize: 12, color: palette.faint),
            ),
          ],
          if (_canAddMore || onClearHops != null) ...[
            const SizedBox(height: 12),
            _ChainActionRow(
              onAdd: _canAddMore ? () => _openHopPicker(context) : null,
              addLabel: 'Add hop',
              onClear: onClearHops,
            ),
          ],
        ],
      ),
    );
  }
}

class _ChainActionRow extends StatelessWidget {
  const _ChainActionRow({this.onAdd, this.addLabel = 'Add hop', this.onClear});

  final VoidCallback? onAdd;
  final String addLabel;
  final VoidCallback? onClear;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    return Wrap(
      spacing: 8,
      runSpacing: 8,
      children: [
        if (onAdd != null)
          Material(
            color: palette.tint(palette.accent, 0.14),
            shape: RoundedRectangleBorder(
              borderRadius: BorderRadius.circular(LockinRadius.control),
              side: BorderSide(color: palette.accent.withValues(alpha: 0.45)),
            ),
            clipBehavior: Clip.antiAlias,
            child: InkWell(
              onTap: onAdd,
              child: Padding(
                padding: const EdgeInsets.symmetric(
                  horizontal: 12,
                  vertical: 8,
                ),
                child: Row(
                  mainAxisSize: MainAxisSize.min,
                  children: [
                    Icon(Icons.add_rounded, size: 16, color: palette.accent),
                    const SizedBox(width: 5),
                    Text(
                      addLabel,
                      style: LockinType.small(palette).copyWith(
                        color: palette.accent,
                        fontWeight: FontWeight.w700,
                        fontSize: 12.5,
                      ),
                    ),
                  ],
                ),
              ),
            ),
          ),
        if (onClear != null)
          Material(
            color: Colors.transparent,
            shape: RoundedRectangleBorder(
              borderRadius: BorderRadius.circular(LockinRadius.control),
              side: BorderSide(color: palette.line),
            ),
            clipBehavior: Clip.antiAlias,
            child: InkWell(
              onTap: onClear,
              child: Padding(
                padding: const EdgeInsets.symmetric(
                  horizontal: 12,
                  vertical: 8,
                ),
                child: Text(
                  'Clear chain',
                  style: LockinType.small(palette).copyWith(
                    color: palette.muted,
                    fontWeight: FontWeight.w600,
                    fontSize: 12.5,
                  ),
                ),
              ),
            ),
          ),
      ],
    );
  }
}

class _EndpointNode extends StatelessWidget {
  const _EndpointNode({
    required this.icon,
    required this.label,
    required this.tag,
    this.tone = LockinTone.neutral,
  });

  final IconData icon;
  final String label;
  final String tag;
  final LockinTone tone;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final color = palette.tone(tone);
    return Padding(
      padding: const EdgeInsets.symmetric(horizontal: 6, vertical: 2),
      child: Row(
        children: [
          Container(
            width: 28,
            height: 28,
            decoration: BoxDecoration(
              color: tone == LockinTone.neutral
                  ? palette.surfaceHigh
                  : color.withValues(alpha: 0.14),
              shape: BoxShape.circle,
            ),
            child: Icon(icon, size: 15, color: color),
          ),
          const SizedBox(width: 10),
          Expanded(
            child: Text(
              label,
              style: LockinType.small(palette)
                  .copyWith(fontWeight: FontWeight.w600, color: palette.muted),
            ),
          ),
          Text(
            tag.toUpperCase(),
            style: LockinType.caption(palette).copyWith(fontSize: 10),
          ),
        ],
      ),
    );
  }
}

class _ChainConnector extends StatelessWidget {
  const _ChainConnector({required this.color});

  final Color color;

  @override
  Widget build(BuildContext context) {
    return Align(
      alignment: Alignment.centerLeft,
      child: Padding(
        padding: const EdgeInsets.only(left: 19),
        child: Container(
          width: 2,
          height: 12,
          decoration: BoxDecoration(
            color: color.withValues(alpha: 0.45),
            borderRadius: BorderRadius.circular(1),
          ),
        ),
      ),
    );
  }
}

class _HopNodeTile extends StatelessWidget {
  const _HopNodeTile({
    required this.index,
    required this.hop,
    required this.isLast,
    required this.canReorder,
    this.onTap,
    this.onRemove,
  });

  final int index;
  final HopStop hop;
  final bool isLast;
  final bool canReorder;
  final VoidCallback? onTap;
  final VoidCallback? onRemove;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final tone = isLast ? LockinTone.ok : LockinTone.accent;
    final color = palette.tone(tone);
    return Material(
      color: palette.background.withValues(alpha: 0.6),
      shape: RoundedRectangleBorder(
        borderRadius: BorderRadius.circular(LockinRadius.control),
        side: BorderSide(color: palette.line),
      ),
      clipBehavior: Clip.antiAlias,
      child: InkWell(
        onTap: onTap,
        child: Padding(
          padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 10),
          child: Row(
            children: [
              Container(
                width: 26,
                height: 26,
                decoration: BoxDecoration(
                  color: color.withValues(alpha: 0.16),
                  borderRadius: BorderRadius.circular(8),
                ),
                alignment: Alignment.center,
                child: Text(
                  '${index + 1}',
                  style: LockinType.small(palette).copyWith(
                    fontWeight: FontWeight.w700,
                    color: color,
                    fontSize: 12,
                  ),
                ),
              ),
              const SizedBox(width: 10),
              Expanded(
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Text(
                      hop.name,
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                      style: LockinType.title(palette).copyWith(fontSize: 14),
                    ),
                    Text(
                      'Hop ${index + 1}',
                      style: LockinType.small(palette).copyWith(fontSize: 12),
                    ),
                  ],
                ),
              ),
              LockinPill(
                label: index == 0 ? 'Entry' : (isLast ? 'Exit' : 'Relay'),
                tone: tone,
              ),
              if (canReorder) ...[
                const SizedBox(width: 6),
                Icon(Icons.swap_vert_rounded, size: 18, color: palette.faint),
              ],
              if (onRemove != null) ...[
                const SizedBox(width: 4),
                InkResponse(
                  onTap: onRemove,
                  radius: 16,
                  child: Padding(
                    padding: const EdgeInsets.all(4),
                    child: Icon(
                      Icons.close_rounded,
                      size: 16,
                      color: palette.faint,
                    ),
                  ),
                ),
              ],
            ],
          ),
        ),
      ),
    );
  }
}
