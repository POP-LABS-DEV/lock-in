import 'package:flutter/material.dart';

import '../../colors.dart';
import '../../icon_badge.dart';
import '../../lockin_button.dart';
import '../../lockin_card.dart';
import '../../lockin_chip.dart';
import '../../lockin_list.dart';
import '../../lockin_pill.dart';
import '../../lockin_scaffold.dart';
import '../../lockin_search_field.dart';
import '../../notice_banner.dart';
import '../../section_label.dart';
import '../../type.dart';
import 'network_badges.dart';
import 'network_views.dart';

class UpstreamListScreen extends StatefulWidget {
  const UpstreamListScreen({
    super.key,
    required this.view,
    this.notice,
    this.onBack,
    this.onActivate,
    this.onNoUpstream,
    this.onRemove,
    this.onEdit,
    this.onAdd,
    this.onConfigureTor,
  });

  final UpstreamListView view;
  final String? notice;
  final VoidCallback? onBack;
  final ValueChanged<String>? onActivate;
  final VoidCallback? onNoUpstream;
  final ValueChanged<String>? onRemove;
  final ValueChanged<String>? onEdit;
  final VoidCallback? onAdd;
  final VoidCallback? onConfigureTor;

  @override
  State<UpstreamListScreen> createState() => _UpstreamListScreenState();
}

class _UpstreamListScreenState extends State<UpstreamListScreen> {
  String _query = '';
  UpstreamProtocol? _protocolFilter;

  List<UpstreamRow> get _filtered {
    final q = _query.trim().toLowerCase();
    return [
      for (final tunnel in widget.view.tunnels)
        if ((_protocolFilter == null || tunnel.protocol == _protocolFilter) &&
            (q.isEmpty ||
                tunnel.name.toLowerCase().contains(q) ||
                tunnel.endpoint.toLowerCase().contains(q) ||
                tunnel.id.toLowerCase().contains(q)))
          tunnel,
    ];
  }

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final view = widget.view;
    final tunnels = view.tunnels;
    final shown = _filtered;
    final anotherActive = tunnels.any((t) => t.active);
    final showSearch = tunnels.length >= 4;
    final protocols = {
      for (final t in tunnels)
        if (t.protocol != UpstreamProtocol.unspecified) t.protocol,
    };

    return LockinScaffold(
      title: 'Upstreams',
      onBack: widget.onBack,
      footer: SizedBox(
        width: double.infinity,
        child: LockinButton(
          label: 'Add upstream',
          icon: Icons.add_rounded,
          onPressed: widget.onAdd,
        ),
      ),
      body: LockinList(
        children: [
          if (widget.notice != null)
            NoticeBanner(message: widget.notice!, tone: NoticeTone.info),
          if (showSearch) ...[
            LockinSearchField(
              hint: 'Search servers or endpoints',
              onChanged: (value) => setState(() => _query = value),
            ),
            if (protocols.length > 1)
              Wrap(
                spacing: 8,
                runSpacing: 8,
                children: [
                  LockinChip(
                    label: 'All (${tunnels.length})',
                    selected: _protocolFilter == null,
                    onTap: () => setState(() => _protocolFilter = null),
                  ),
                  for (final proto in protocols)
                    LockinChip(
                      label: _filterLabel(proto, tunnels),
                      selected: _protocolFilter == proto,
                      onTap: () => setState(() => _protocolFilter = proto),
                    ),
                ],
              ),
          ],
          const SectionLabel(text: 'Direct'),
          _DirectRouteCard(
            selected: view.noUpstreamActive,
            onTap: view.noUpstreamActive ? null : widget.onNoUpstream,
          ),
          if (widget.onConfigureTor != null &&
              !tunnels.any((t) => t.protocol == UpstreamProtocol.tor)) ...[
            const SizedBox(height: 8),
            LockinCard(
              onTap: widget.onConfigureTor,
              padding: const EdgeInsets.all(15),
              child: Row(
                children: [
                  const IconBadge(
                    icon: Icons.hub_outlined,
                    tone: LockinTone.ok,
                    tinted: true,
                    size: 40,
                  ),
                  const SizedBox(width: 12),
                  Expanded(
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: [
                        Text(
                          'Set up Tor upstream',
                          style: LockinType.title(palette)
                              .copyWith(fontSize: 15),
                        ),
                        const SizedBox(height: 3),
                        Text(
                          'Built-in Arti Tor client with optional obfs4/snowflake bridges.',
                          style: LockinType.small(palette),
                        ),
                      ],
                    ),
                  ),
                  Icon(Icons.chevron_right_rounded, color: palette.faint),
                ],
              ),
            ),
          ],
          SectionLabel(
            text: 'Tunnels',
            trailing: tunnels.isEmpty ? null : '${tunnels.length}',
          ),
          if (tunnels.isEmpty)
            LockinCard(
              padding: const EdgeInsets.symmetric(horizontal: 18, vertical: 22),
              child: Row(
                children: [
                  const IconBadge(
                    icon: Icons.vpn_lock_outlined,
                    tone: LockinTone.accent,
                    tinted: true,
                    size: 40,
                  ),
                  const SizedBox(width: 14),
                  Expanded(
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: [
                        Text(
                          'No tunnels imported yet',
                          style: LockinType.title(palette)
                              .copyWith(fontSize: 15),
                        ),
                        const SizedBox(height: 3),
                        Text(
                          'Add a WireGuard, OpenVPN, or Tor tunnel',
                          style: LockinType.small(palette),
                        ),
                      ],
                    ),
                  ),
                ],
              ),
            )
          else if (shown.isEmpty)
            LockinCard(
              padding: const EdgeInsets.symmetric(horizontal: 18, vertical: 20),
              child: Text(
                'No servers match that filter.',
                style: LockinType.body(palette),
              ),
            )
          else
            for (final tunnel in shown)
              _ServerCard(
                tunnel: tunnel,
                vpnRunning: view.vpnRunning,
                anotherActive: anotherActive && !tunnel.active,
                onActivate: widget.onActivate,
                onEdit: tunnel.protocol == UpstreamProtocol.tor
                    ? (widget.onConfigureTor == null
                          ? null
                          : (_) => widget.onConfigureTor!())
                    : widget.onEdit,
                onRemove: widget.onRemove,
              ),
        ],
      ),
    );
  }

  String _filterLabel(UpstreamProtocol proto, List<UpstreamRow> tunnels) {
    final count = tunnels.where((t) => t.protocol == proto).length;
    final name = switch (proto) {
      UpstreamProtocol.wireGuard => 'WireGuard',
      UpstreamProtocol.openVpn => 'OpenVPN',
      UpstreamProtocol.tor => 'Tor',
      UpstreamProtocol.unspecified => 'Other',
    };
    return '$name ($count)';
  }
}

class _DirectRouteCard extends StatelessWidget {
  const _DirectRouteCard({required this.selected, this.onTap});

  final bool selected;
  final VoidCallback? onTap;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    return LockinCard(
      onTap: onTap,
      selected: selected,
      glow: selected ? palette.ok : null,
      borderColor: selected ? palette.ok.withValues(alpha: 0.5) : null,
      padding: const EdgeInsets.all(15),
      child: Row(
        children: [
          IconBadge(
            icon: Icons.public_rounded,
            tone: selected ? LockinTone.ok : LockinTone.accent,
            tinted: selected,
            size: 40,
          ),
          const SizedBox(width: 12),
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Row(
                  children: [
                    Expanded(
                      child: Text(
                        'No upstream',
                        style: LockinType.title(palette).copyWith(fontSize: 15),
                      ),
                    ),
                    if (selected)
                      const LockinPill(
                        label: 'Selected',
                        tone: LockinTone.ok,
                        dot: true,
                      ),
                  ],
                ),
                const SizedBox(height: 3),
                Text(
                  'Use this device’s internet directly. Lock-In filtering stays on.',
                  style: LockinType.small(palette),
                ),
              ],
            ),
          ),
        ],
      ),
    );
  }
}

class _ServerCard extends StatelessWidget {
  const _ServerCard({
    required this.tunnel,
    required this.vpnRunning,
    required this.anotherActive,
    this.onActivate,
    this.onEdit,
    this.onRemove,
  });

  final UpstreamRow tunnel;
  final bool vpnRunning;
  final bool anotherActive;
  final ValueChanged<String>? onActivate;
  final ValueChanged<String>? onEdit;
  final ValueChanged<String>? onRemove;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final active = tunnel.active;
    final connected = tunnel.link == UpstreamLink.connected;
    final failed = tunnel.link == UpstreamLink.failed;
    final protoTone = tunnel.protocol == UpstreamProtocol.unspecified
        ? (active ? LockinTone.ok : LockinTone.accent)
        : protocolTone(tunnel.protocol);
    final accentColor = failed
        ? palette.danger
        : (connected || active ? palette.ok : palette.line);
    final actionLabel = anotherActive
        ? 'Switch to'
        : (vpnRunning ? 'Connect' : 'Select');
    final hasFooter =
        tunnel.protocol != UpstreamProtocol.unspecified ||
        (!active && onActivate != null) ||
        onEdit != null ||
        onRemove != null;

    return LockinCard(
      glow: active ? (failed ? palette.danger : palette.ok) : null,
      borderColor: active
          ? accentColor.withValues(alpha: 0.48)
          : (failed ? palette.danger.withValues(alpha: 0.35) : null),
      padding: EdgeInsets.zero,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Padding(
            padding: const EdgeInsets.fromLTRB(15, 14, 15, 13),
            child: Row(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                IconBadge(
                  icon: protocolIcon(tunnel.protocol),
                  tone: failed ? LockinTone.danger : protoTone,
                  tinted: active || failed,
                  size: 40,
                ),
                const SizedBox(width: 12),
                Expanded(
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      Row(
                        crossAxisAlignment: CrossAxisAlignment.center,
                        children: [
                          Expanded(
                            child: Text(
                              tunnel.name,
                              maxLines: 1,
                              overflow: TextOverflow.ellipsis,
                              style: LockinType.title(palette)
                                  .copyWith(fontSize: 15),
                            ),
                          ),
                          const SizedBox(width: 8),
                          if (tunnel.link != UpstreamLink.unspecified)
                            LinkBadge(link: tunnel.link)
                          else if (active)
                            const LockinPill(
                              label: 'Selected',
                              tone: LockinTone.ok,
                              dot: true,
                            ),
                        ],
                      ),
                      const SizedBox(height: 4),
                      Text(
                        tunnel.statusLabel.isNotEmpty
                            ? tunnel.statusLabel
                            : (tunnel.endpoint.isEmpty
                                  ? tunnel.id
                                  : tunnel.endpoint),
                        maxLines: 1,
                        overflow: TextOverflow.ellipsis,
                        style: LockinType.small(palette).copyWith(
                          fontSize: 12.5,
                          fontFeatures: const [FontFeature.tabularFigures()],
                        ),
                      ),
                    ],
                  ),
                ),
              ],
            ),
          ),
          if (hasFooter) ...[
            Divider(height: 1, color: palette.line),
            Padding(
              padding: const EdgeInsets.symmetric(horizontal: 14, vertical: 10),
              child: Row(
                children: [
                  if (tunnel.protocol != UpstreamProtocol.unspecified)
                    ProtocolBadge(protocol: tunnel.protocol),
                  const Spacer(),
                  if (!active && onActivate != null && tunnel.ready) ...[
                    _ActionChip(
                      label: actionLabel,
                      color: palette.accent,
                      filled: true,
                      onTap: () => onActivate!(tunnel.id),
                    ),
                    const SizedBox(width: 8),
                  ] else if (!active && !tunnel.ready) ...[
                    const LockinPill(
                      label: 'Not ready',
                      tone: LockinTone.accent,
                    ),
                    const SizedBox(width: 8),
                  ],
                  if (onEdit != null) ...[
                    _ActionChip(
                      label: tunnel.protocol == UpstreamProtocol.tor
                          ? 'Configure'
                          : 'Edit',
                      color: palette.text,
                      onTap: () => onEdit!(tunnel.id),
                    ),
                  ],
                  if (onRemove != null) ...[
                    const SizedBox(width: 8),
                    _ActionChip(
                      label: 'Remove',
                      color: palette.danger,
                      onTap: () => onRemove!(tunnel.id),
                    ),
                  ],
                ],
              ),
            ),
          ],
        ],
      ),
    );
  }
}

class _ActionChip extends StatelessWidget {
  const _ActionChip({
    required this.label,
    required this.color,
    this.filled = false,
    required this.onTap,
  });

  final String label;
  final Color color;
  final bool filled;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    return Material(
      color: filled ? color.withValues(alpha: 0.16) : palette.surfaceHigh,
      shape: RoundedRectangleBorder(
        borderRadius: BorderRadius.circular(LockinRadius.pill),
        side: BorderSide(
          color: filled ? color.withValues(alpha: 0.42) : palette.line,
        ),
      ),
      clipBehavior: Clip.antiAlias,
      child: InkWell(
        onTap: onTap,
        child: Padding(
          padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 6),
          child: Text(
            label,
            style: LockinType.small(palette).copyWith(
              fontSize: 12.5,
              fontWeight: FontWeight.w600,
              color: color,
            ),
          ),
        ),
      ),
    );
  }
}
