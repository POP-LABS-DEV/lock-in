import 'package:flutter/material.dart';

import '../../colors.dart';
import '../../components/disabled_row.dart';
import '../../icon_badge.dart';
import '../../lockin_button.dart';
import '../../lockin_card.dart';
import '../../lockin_list.dart';
import '../../lockin_pill.dart';
import '../../lockin_scaffold.dart';
import '../../lockin_text_field.dart';
import '../../notice_banner.dart';
import '../../section_label.dart';
import '../../type.dart';

/// Tor upstream. An empty bridge line is normal Tor. The line is not a connection.
class TorUpstreamScreen extends StatelessWidget {
  const TorUpstreamScreen({
    super.key,
    required this.headline,
    this.notice,
    this.bridgeController,
    this.onBridgeLine,
    this.onAdd,
    this.onUse,
    this.useEnabled = false,
    this.busy = false,
    this.locked = false,
    this.onBack,
  });

  final String headline;
  final String? notice;
  final TextEditingController? bridgeController;
  final ValueChanged<String>? onBridgeLine;
  final VoidCallback? onAdd;
  final VoidCallback? onUse;
  final bool useEnabled;
  final bool busy;
  final bool locked;
  final VoidCallback? onBack;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final tone = _statusTone(headline);
    final pill = _statusPill(headline);
    final progress = _bootstrapPercent(headline);

    final controls = LockinCard(
      padding: const EdgeInsets.all(16),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Text('Bridge Configuration', style: LockinType.title(palette)),
          const SizedBox(height: 4),
          Text(
            'Empty uses normal Tor. A saved line is not a connection.',
            style: LockinType.small(palette),
          ),
          const SizedBox(height: 12),
          LockinTextField(
            label: 'Bridge Line',
            hint: 'Bridge obfs4 … or leave empty',
            minLines: 2,
            controller: bridgeController,
            onChanged: onBridgeLine,
          ),
          const SizedBox(height: 16),
          LockinButton(
            label: 'Add Tor',
            icon: Icons.hub_outlined,
            onPressed: busy ? null : onAdd,
          ),
          const SizedBox(height: 8),
          LockinButton(
            label: 'Use Tor',
            icon: Icons.power_settings_new_rounded,
            kind: LockinButtonKind.secondary,
            onPressed: useEnabled && !busy ? onUse : null,
          ),
        ],
      ),
    );

    return LockinScaffold(
      title: 'Tor',
      onBack: onBack,
      body: LockinList(
        children: [
          LockinCard(
            glow: tone == LockinTone.neutral ? null : palette.tone(tone),
            borderColor: tone == LockinTone.neutral
                ? null
                : palette.tone(tone).withValues(alpha: 0.4),
            padding: const EdgeInsets.all(18),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Row(
                  children: [
                    IconBadge(
                      icon: Icons.hub_outlined,
                      tone: tone,
                      tinted: tone != LockinTone.neutral,
                      size: 42,
                    ),
                    const SizedBox(width: 12),
                    Expanded(
                      child: Column(
                        crossAxisAlignment: CrossAxisAlignment.start,
                        children: [
                          Text(
                            headline,
                            style: LockinType.title(palette)
                                .copyWith(fontSize: 17),
                          ),
                          const SizedBox(height: 4),
                          Wrap(
                            spacing: 6,
                            runSpacing: 6,
                            children: [
                              LockinPill(label: pill, tone: tone, dot: true),
                              const LockinPill(
                                label: 'TCP only',
                                tone: LockinTone.neutral,
                              ),
                            ],
                          ),
                        ],
                      ),
                    ),
                  ],
                ),
                if (progress != null) ...[
                  const SizedBox(height: 14),
                  ClipRRect(
                    borderRadius: BorderRadius.circular(LockinRadius.pill),
                    child: LinearProgressIndicator(
                      value: progress / 100,
                      minHeight: 6,
                      backgroundColor: palette.surfaceHigh,
                      valueColor: AlwaysStoppedAnimation(palette.info),
                    ),
                  ),
                ],
              ],
            ),
          ),
          const NoticeBanner(
            message: 'UDP and ICMP stay dropped while Tor is the upstream. Bootstrapping is not connected.',
          ),
          if (notice != null) NoticeBanner(message: notice!),
          const SectionLabel(text: 'Setup'),
          if (locked)
            DisabledRow(reason: 'Upstream changes are locked.', child: controls)
          else
            controls,
        ],
      ),
    );
  }

  LockinTone _statusTone(String text) {
    final lower = text.toLowerCase();
    if (lower.startsWith('connected')) return LockinTone.ok;
    if (lower.startsWith('bootstrapping')) return LockinTone.info;
    if (lower.startsWith('failed')) return LockinTone.danger;
    return LockinTone.neutral;
  }

  String _statusPill(String text) {
    final lower = text.toLowerCase();
    if (lower.startsWith('connected')) return 'Ready';
    if (lower.startsWith('bootstrapping')) return 'Bootstrapping';
    if (lower.startsWith('dormant')) return 'Dormant';
    if (lower.startsWith('failed')) return 'Failed';
    return 'Standby';
  }

  double? _bootstrapPercent(String text) {
    final match = RegExp(r'(\d+)\s*%').firstMatch(text);
    if (match == null) return null;
    final value = double.tryParse(match.group(1) ?? '');
    if (value == null) return null;
    return value.clamp(0, 100);
  }
}
