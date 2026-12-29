import 'package:flutter/material.dart';

import '../../colors.dart';
import '../../lockin_button.dart';
import '../../lockin_list.dart';
import '../../lockin_pill.dart';
import '../../lockin_scaffold.dart';
import '../../notice_banner.dart';
import '../../section_label.dart';
import '../../type.dart';
import 'permissions_screen.dart';
import 'segment_meter.dart';

/// One first-run setup step: what it is for, the permissions in it, and how to go on.
class SetupStepScreen extends StatelessWidget {
  const SetupStepScreen({
    super.key,
    required this.index,
    required this.count,
    required this.headline,
    required this.body,
    this.needed = const [],
    this.optional = const [],
    this.extra,
    this.notice,
    this.primaryLabel,
    this.primaryIcon = Icons.open_in_new_rounded,
    this.onPrimary,
    this.secondaryLabel,
    this.onSecondary,
    this.onFix,
    this.onBack,
    this.optionalStep = false,
  });

  /// Zero-based.
  final int index;
  final int count;
  final String headline;
  final String body;
  final List<PermissionLine> needed;
  final List<PermissionLine> optional;
  final Widget? extra;
  final String? notice;
  final String? primaryLabel;
  final IconData primaryIcon;
  final VoidCallback? onPrimary;
  final String? secondaryLabel;
  final VoidCallback? onSecondary;
  final ValueChanged<String>? onFix;
  final VoidCallback? onBack;
  final bool optionalStep;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final primary = primaryLabel;
    final secondary = secondaryLabel;
    final fix = onFix;
    final note = notice;
    final rest = extra;
    return LockinScaffold(
      title: 'Setup',
      onBack: onBack,
      footer: Column(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          if (primary != null)
            LockinButton(
              label: primary,
              icon: primaryIcon,
              onPressed: onPrimary,
            ),
          if (primary != null && secondary != null) const SizedBox(height: 4),
          if (secondary != null)
            TextButton(onPressed: onSecondary, child: Text(secondary)),
        ],
      ),
      body: LockinList(
        children: [
          Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Row(
                children: [
                  Text(
                    'Step ${index + 1} of $count',
                    style: LockinType.small(palette),
                  ),
                  if (optionalStep) ...[
                    const SizedBox(width: 8),
                    const LockinPill(label: 'Optional'),
                  ],
                ],
              ),
              const SizedBox(height: 10),
              SegmentMeter(
                tones: [
                  for (var i = 0; i < count; i++)
                    i < index
                        ? LockinTone.ok
                        : (i == index ? LockinTone.accent : LockinTone.neutral),
                ],
                height: 4,
              ),
              const SizedBox(height: 18),
              Text(headline, style: LockinType.hero(palette)),
              const SizedBox(height: 8),
              Text(body, style: LockinType.body(palette)),
            ],
          ),
          if (needed.isNotEmpty) ...[
            const SectionLabel(text: 'Needed'),
            for (final item in needed)
              PermissionCard(
                permission: item,
                onTap: item.granted || fix == null
                    ? null
                    : () => fix(item.step),
              ),
          ],
          if (optional.isNotEmpty) ...[
            const SectionLabel(text: 'Optional'),
            for (final item in optional)
              PermissionCard(
                permission: item,
                optional: true,
                onTap: item.granted || fix == null
                    ? null
                    : () => fix(item.step),
              ),
          ],
          ?rest,
          if (note != null) NoticeBanner(message: note),
        ],
      ),
    );
  }
}
