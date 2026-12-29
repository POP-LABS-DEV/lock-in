import 'package:flutter/material.dart';

import '../../colors.dart';
import '../../lockin_button.dart';
import '../../lockin_card.dart';
import '../../lockin_pill.dart';
import '../../type.dart';
import 'network_badges.dart';
import 'network_views.dart';

/// Primary VPN status, active server route, and connect/disconnect control.
class VpnConnectionHero extends StatelessWidget {
  const VpnConnectionHero({
    super.key,
    required this.view,
    this.onUpstreams,
    this.onTurnOn,
    this.onTurnOff,
  });

  final NetworkHomeView view;
  final VoidCallback? onUpstreams;
  final VoidCallback? onTurnOn;
  final VoidCallback? onTurnOff;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final tone = view.tone;
    final mark = palette.tone(tone);
    final active = view.power.running || tone == LockinTone.ok;
    final alert = tone == LockinTone.danger;
    final border = alert
        ? palette.danger.withValues(alpha: 0.42)
        : (active ? mark.withValues(alpha: 0.32) : palette.line);
    final upstreamName = _upstreamTitle(view);
    final hasRouteDetail =
        view.endpoint.isNotEmpty || view.handshake.isNotEmpty;

    return LockinCard(
      glow: tone == LockinTone.neutral ? null : mark,
      borderColor: border,
      padding: const EdgeInsets.all(18),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Row(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              _StatusEmblem(
                tone: tone,
                active: active,
                protocol: view.protocol,
              ),
              const SizedBox(width: 14),
              Expanded(
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Wrap(
                      spacing: 6,
                      runSpacing: 6,
                      crossAxisAlignment: WrapCrossAlignment.center,
                      children: [
                        LockinPill(label: view.pill, tone: tone, dot: true),
                        if (view.protocol != UpstreamProtocol.unspecified)
                          ProtocolBadge(protocol: view.protocol),
                      ],
                    ),
                    const SizedBox(height: 8),
                    Text(
                      view.headline,
                      style: LockinType.title(palette)
                          .copyWith(fontSize: 18, height: 1.2),
                    ),
                    if (view.detail.isNotEmpty) ...[
                      const SizedBox(height: 4),
                      Text(
                        _sentence(view.detail),
                        style: LockinType.small(palette),
                      ),
                    ],
                  ],
                ),
              ),
            ],
          ),
          const SizedBox(height: 16),
          _ActiveRouteTile(
            name: upstreamName,
            endpoint: view.endpoint,
            handshake: view.handshake,
            hasRouteDetail: hasRouteDetail,
            hopCount: view.hops.length,
            tone: tone,
            onTap: onUpstreams,
          ),
          const SizedBox(height: 14),
          _HeroPowerControl(
            power: view.power,
            onTurnOn: onTurnOn,
            onTurnOff: onTurnOff,
          ),
        ],
      ),
    );
  }

  String _upstreamTitle(NetworkHomeView view) {
    if (view.activeName.isNotEmpty) return view.activeName;
    if (view.upstreamLabel.isNotEmpty) return view.upstreamLabel;
    return 'No upstream selected';
  }
}

class _StatusEmblem extends StatelessWidget {
  const _StatusEmblem({
    required this.tone,
    required this.active,
    required this.protocol,
  });

  final LockinTone tone;
  final bool active;
  final UpstreamProtocol protocol;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final color = palette.tone(tone);
    final icon = switch (tone) {
      LockinTone.ok => Icons.verified_user_rounded,
      LockinTone.danger => Icons.gpp_bad_outlined,
      LockinTone.info =>
        protocol == UpstreamProtocol.unspecified
            ? Icons.vpn_lock_rounded
            : protocolIcon(protocol),
      _ => Icons.shield_outlined,
    };
    return Container(
      width: 52,
      height: 52,
      decoration: BoxDecoration(
        shape: BoxShape.circle,
        color: color.withValues(alpha: active ? 0.14 : 0.08),
        border: Border.all(
          color: color.withValues(alpha: active ? 0.42 : 0.22),
          width: 1.2,
        ),
      ),
      child: Center(
        child: Container(
          width: 38,
          height: 38,
          decoration: BoxDecoration(
            shape: BoxShape.circle,
            color: color.withValues(alpha: active ? 0.20 : 0.10),
          ),
          child: Icon(icon, size: 20, color: color),
        ),
      ),
    );
  }
}

class _ActiveRouteTile extends StatelessWidget {
  const _ActiveRouteTile({
    required this.name,
    required this.endpoint,
    required this.handshake,
    required this.hasRouteDetail,
    required this.hopCount,
    required this.tone,
    this.onTap,
  });

  final String name;
  final String endpoint;
  final String handshake;
  final bool hasRouteDetail;
  final int hopCount;
  final LockinTone tone;
  final VoidCallback? onTap;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final mark = palette.tone(tone);
    return Material(
      color: palette.background.withValues(alpha: 0.65),
      shape: RoundedRectangleBorder(
        borderRadius: BorderRadius.circular(LockinRadius.control),
        side: BorderSide(color: palette.line),
      ),
      clipBehavior: Clip.antiAlias,
      child: InkWell(
        onTap: onTap,
        child: Padding(
          padding: const EdgeInsets.symmetric(horizontal: 14, vertical: 12),
          child: Row(
            children: [
              Container(
                width: 8,
                height: 8,
                decoration: BoxDecoration(color: mark, shape: BoxShape.circle),
              ),
              const SizedBox(width: 12),
              Expanded(
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Row(
                      children: [
                        Text(
                          'UPSTREAM',
                          style: LockinType.caption(palette)
                              .copyWith(fontSize: 10),
                        ),
                        if (hopCount > 1) ...[
                          const SizedBox(width: 6),
                          Text(
                            '· $hopCount hops',
                            style: LockinType.caption(palette)
                                .copyWith(fontSize: 10, color: palette.accent),
                          ),
                        ],
                      ],
                    ),
                    const SizedBox(height: 2),
                    Text(
                      name,
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                      style: LockinType.title(palette).copyWith(fontSize: 15),
                    ),
                    if (hasRouteDetail) ...[
                      const SizedBox(height: 4),
                      Wrap(
                        spacing: 10,
                        runSpacing: 4,
                        children: [
                          if (endpoint.isNotEmpty)
                            _MetaChip(
                              icon: Icons.lan_outlined,
                              text: endpoint,
                              tabular: true,
                            ),
                          if (handshake.isNotEmpty)
                            _MetaChip(
                              icon: Icons.sync_alt_rounded,
                              text: handshake,
                            ),
                        ],
                      ),
                    ],
                  ],
                ),
              ),
              if (onTap != null) ...[
                const SizedBox(width: 8),
                Icon(
                  Icons.chevron_right_rounded,
                  size: 20,
                  color: palette.faint,
                ),
              ],
            ],
          ),
        ),
      ),
    );
  }
}

class _MetaChip extends StatelessWidget {
  const _MetaChip({
    required this.icon,
    required this.text,
    this.tabular = false,
  });

  final IconData icon;
  final String text;
  final bool tabular;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    return Row(
      mainAxisSize: MainAxisSize.min,
      children: [
        Icon(icon, size: 13, color: palette.faint),
        const SizedBox(width: 4),
        Text(
          text,
          style: LockinType.small(palette).copyWith(
            fontSize: 12,
            fontFeatures: tabular ? const [FontFeature.tabularFigures()] : null,
          ),
        ),
      ],
    );
  }
}

class _HeroPowerControl extends StatelessWidget {
  const _HeroPowerControl({required this.power, this.onTurnOn, this.onTurnOff});

  final VpnPower power;
  final VoidCallback? onTurnOn;
  final VoidCallback? onTurnOff;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final action =
        power.action ??
        (power.running ? FooterAction.stop : FooterAction.start);
    if (action == FooterAction.none) return const SizedBox.shrink();
    final label = power.label.isNotEmpty ? power.label : _label(action);
    if (action == FooterAction.start) {
      final blocked = power.blocked;
      return Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          LockinButton(
            label: label,
            icon: Icons.power_settings_new_rounded,
            onPressed: blocked.isEmpty ? onTurnOn : null,
          ),
          if (blocked.isNotEmpty) ...[
            const SizedBox(height: 8),
            Text(
              blocked,
              textAlign: TextAlign.center,
              style: LockinType.small(palette),
            ),
          ],
        ],
      );
    }
    return LockinButton(
      label: label,
      icon: action == FooterAction.cancel
          ? Icons.close_rounded
          : Icons.power_settings_new_rounded,
      kind: LockinButtonKind.secondary,
      onPressed: onTurnOff,
    );
  }

  String _label(FooterAction action) {
    return switch (action) {
      FooterAction.cancel => 'Cancel',
      FooterAction.stop => 'Stop',
      FooterAction.start => 'Start networking',
      FooterAction.none => '',
    };
  }
}

String _sentence(String text) {
  if (text.isEmpty) return text;
  final lead = text[0].toUpperCase();
  if (lead == text[0]) return text;
  return lead + text.substring(1);
}
