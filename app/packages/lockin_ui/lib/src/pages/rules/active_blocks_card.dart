import 'dart:typed_data';

import 'package:flutter/material.dart';

import '../../colors.dart';
import '../../lockin_card.dart';
import '../../lockin_pill.dart';
import '../../pages/rules/target_icon.dart';
import '../../type.dart';
import 'time_left_section.dart';
import 'upcoming_blocks_section.dart';
import 'v2/models/site_list_label.dart';

/// One app, site, or whole rule that is blocked right now.
class ActiveBlockEntry {
  const ActiveBlockEntry({
    required this.id,
    required this.flowId,
    required this.targetKey,
    required this.title,
    required this.untilLabel,
    required this.untilUnixMs,
    this.icon = Icons.apps_outlined,
    this.tone,
    this.image,
  });

  final String id;
  final String flowId;
  final String targetKey;
  final String title;
  final String untilLabel;
  final int untilUnixMs;
  final IconData icon;
  final LockinTone? tone;
  final Uint8List? image;
}

/// A block that was dismissed and can be turned back on.
class DismissedBlock {
  const DismissedBlock({
    required this.grantId,
    required this.flowId,
    required this.targetKey,
    required this.title,
    required this.ruleTitle,
    required this.untilLabel,
    required this.untilUnixMs,
    this.icon = Icons.apps_outlined,
    this.tone,
    this.image,
  });

  final String grantId;
  final String flowId;
  final String targetKey;
  final String title;
  final String ruleTitle;
  final String untilLabel;
  final int untilUnixMs;
  final IconData icon;
  final LockinTone? tone;
  final Uint8List? image;
}

/// Rows that share one rule.
class ActiveBlockGroupView {
  const ActiveBlockGroupView({
    required this.flowId,
    required this.title,
    required this.cause,
    required this.entries,
  });

  final String flowId;
  final String title;
  final String cause;
  final List<ActiveBlockEntry> entries;
}

/// Name shown for a live block. Installed apps and site lists win over the raw key.
String activeBlockTitle({
  required String targetKey,
  required String rawTitle,
  Map<String, String> labels = const {},
}) {
  if (targetKey.isEmpty) return rawTitle;
  final installed = labels[targetKey]?.trim() ?? '';
  if (installed.isNotEmpty) return installed;
  final slug = siteListSlug(id: targetKey);
  final known = siteListNames[slug];
  final raw = rawTitle.trim().isEmpty ? targetKey : rawTitle.trim();
  final generic = raw == targetKey || raw == slug || raw == 'Block site list';
  if (known != null && generic) return known;
  if (!generic) return raw;
  return _readableTarget(raw);
}

String _readableTarget(String raw) {
  if (raw.contains('.') || raw.contains(' ') || raw.contains('/')) return raw;
  if (!RegExp(r'^[a-z0-9][a-z0-9_-]*$').hasMatch(raw)) return raw;
  final words = raw
      .split(RegExp(r'[-_]'))
      .where((part) => part.isNotEmpty)
      .map(
        (word) => word.length == 1
            ? word
            : '${word[0].toUpperCase()}${word.substring(1)}',
      );
  return words.join(' ');
}

/// Compact blocked-now / time-left card on Rules home.
class ActiveBlocksCard extends StatelessWidget {
  const ActiveBlocksCard({
    super.key,
    this.groups = const [],
    this.dismissed = const [],
    this.quotas = const [],
    this.upcoming = const [],
    this.onOpen,
  });

  final List<ActiveBlockGroupView> groups;

  /// Releases that are still open. Shown on the card when nothing else is active.
  final List<DismissedBlock> dismissed;

  /// Tracked time/open allowances remaining across enabled quota rules.
  final List<ActiveQuotaRow> quotas;

  /// Scheduled or Night blocks starting soon.
  final List<UpcomingBlockRow> upcoming;

  /// Opens the Current Blocks screen.
  final VoidCallback? onOpen;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final shown = [
      for (final group in groups)
        if (group.entries.isNotEmpty) group,
    ];
    final entries = [for (final group in shown) ...group.entries];
    final live = entries.isNotEmpty;
    if (!live && dismissed.isEmpty && quotas.isEmpty && upcoming.isEmpty) {
      return const SizedBox.shrink();
    }

    late final String tag;
    late final String headline;
    late final String pillLabel;
    late final LockinTone pillTone;
    late final bool pillDot;
    String? trailingCaption;
    Color? cardGlow;
    Color? cardBorder;
    Color? cardSideBar;
    late final List<(String, IconData, Uint8List?, LockinTone?)> preview;
    if (live) {
      final times = [
        for (final entry in entries) (entry.untilLabel, entry.untilUnixMs),
      ];
      final first = times.first.$1;
      final oneMoment = times.every((time) => time.$1 == first);
      tag = 'BLOCKED';
      headline = oneMoment
          ? first
          : times.reduce((a, b) => a.$2 <= b.$2 ? a : b).$1;
      final count = entries.length;
      pillLabel = '$count ${count == 1 ? 'block' : 'blocks'}';
      pillTone = LockinTone.danger;
      pillDot = true;
      trailingCaption = oneMoment ? null : 'earliest';
      cardGlow = palette.danger;
      cardBorder = palette.danger.withValues(alpha: 0.28);
      cardSideBar = palette.danger;
      preview = [
        for (final entry in entries.take(3))
          (entry.title, entry.icon, entry.image, entry.tone),
      ];
    } else if (quotas.isNotEmpty) {
      final tightest = quotas.first;
      final urgent = tightest.isExhausted || tightest.isLow;
      tag = 'TIME LEFT';
      headline = tightest.remainingLabel;
      pillLabel = '${quotas.length} ${quotas.length == 1 ? 'limit' : 'limits'}';
      pillTone = urgent ? LockinTone.danger : LockinTone.accent;
      pillDot = urgent;
      cardGlow = urgent ? palette.danger : palette.accent;
      cardBorder = urgent ? palette.danger.withValues(alpha: 0.26) : null;
      cardSideBar = urgent ? palette.danger : palette.accent;
      preview = [
        for (final q in quotas.take(3)) (q.title, q.icon, q.image, q.tone),
      ];
    } else if (upcoming.isNotEmpty) {
      final next = upcoming.first;
      tag = 'COMING UP';
      headline = next.title;
      pillLabel = next.startsInLabel;
      pillTone = LockinTone.info;
      pillDot = false;
      cardGlow = palette.info;
      cardBorder = palette.info.withValues(alpha: 0.24);
      cardSideBar = palette.info;
      preview = [
        for (final u in upcoming.take(3)) (u.title, u.icon, u.image, u.tone),
      ];
    } else {
      final times = [
        for (final block in dismissed) (block.untilLabel, block.untilUnixMs),
      ];
      final first = times.first.$1;
      final oneMoment = times.every((time) => time.$1 == first);
      tag = 'DISMISSED';
      headline = oneMoment
          ? first
          : times.reduce((a, b) => a.$2 <= b.$2 ? a : b).$1;
      pillLabel = '${dismissed.length} open';
      pillTone = LockinTone.neutral;
      pillDot = false;
      cardSideBar = palette.line;
      preview = [
        for (final block in dismissed.take(3))
          (block.title, block.icon, block.image, block.tone),
      ];
    }

    return LockinCard(
      key: const Key('active-blocks-card'),
      onTap: onOpen,
      sideBar: cardSideBar,
      borderColor: cardBorder,
      glow: cardGlow,
      padding: const EdgeInsets.fromLTRB(14, 13, 14, 12),
      child: Column(
        mainAxisAlignment: MainAxisAlignment.spaceBetween,
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            mainAxisSize: MainAxisSize.min,
            children: [
              Row(
                children: [
                  Text(
                    tag,
                    style: LockinType.caption(palette).copyWith(
                      fontSize: 10.5,
                      fontWeight: FontWeight.w700,
                      letterSpacing: 0.9,
                    ),
                  ),
                  const SizedBox(width: 8),
                  LockinPill(label: pillLabel, tone: pillTone, dot: pillDot),
                  if (trailingCaption != null) ...[
                    const SizedBox(width: 6),
                    Flexible(
                      child: Text(
                        trailingCaption,
                        maxLines: 1,
                        overflow: TextOverflow.ellipsis,
                        style: LockinType.small(palette)
                            .copyWith(fontSize: 11, color: palette.faint),
                      ),
                    ),
                  ],
                ],
              ),
              const SizedBox(height: 6),
              Text(
                headline,
                maxLines: 1,
                overflow: TextOverflow.ellipsis,
                style: LockinType.numeral(palette)
                    .copyWith(fontSize: 22, height: 1.15, letterSpacing: -0.4),
              ),
              if (live && quotas.isNotEmpty) ...[
                const SizedBox(height: 8),
                Row(
                  children: [
                    Icon(Icons.timer_outlined, size: 13, color: palette.accent),
                    const SizedBox(width: 5),
                    Expanded(
                      child: Text(
                        'Tightest limit: ${quotas.first.title} · ${quotas.first.remainingLabel}',
                        maxLines: 1,
                        overflow: TextOverflow.ellipsis,
                        style: LockinType.small(palette)
                            .copyWith(fontSize: 11.5, color: palette.muted),
                      ),
                    ),
                  ],
                ),
                const SizedBox(height: 6),
                ClipRRect(
                  borderRadius: BorderRadius.circular(LockinRadius.pill),
                  child: SizedBox(
                    height: 4,
                    child: ColoredBox(
                      color: palette.surfaceHigh,
                      child: Align(
                        alignment: Alignment.centerLeft,
                        child: FractionallySizedBox(
                          widthFactor: quotas.first.fractionRemaining.clamp(
                            0.03,
                            1.0,
                          ),
                          heightFactor: 1,
                          child: DecoratedBox(
                            decoration: BoxDecoration(
                              gradient: LinearGradient(
                                colors: [
                                  (quotas.first.isExhausted ||
                                              quotas.first.isLow
                                          ? palette.danger
                                          : palette.accent)
                                      .withValues(alpha: 0.65),
                                  quotas.first.isExhausted || quotas.first.isLow
                                      ? palette.danger
                                      : palette.accent,
                                ],
                              ),
                            ),
                          ),
                        ),
                      ),
                    ),
                  ),
                ),
              ],
            ],
          ),
          Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            mainAxisSize: MainAxisSize.min,
            children: [
              const SizedBox(height: 10),
              Container(height: 1, color: palette.line.withValues(alpha: 0.65)),
              const SizedBox(height: 9),
              Row(
                children: [
                  for (var i = 0; i < preview.length; i++) ...[
                    if (i > 0) const SizedBox(width: 6),
                    TargetIcon(
                      name: preview[i].$1,
                      icon: preview[i].$2,
                      image: preview[i].$3,
                      tone: preview[i].$4,
                      size: 22,
                    ),
                  ],
                  const SizedBox(width: 8),
                  Expanded(
                    child: Text(
                      preview.map((entry) => entry.$1).join(', '),
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                      style: LockinType.small(palette)
                          .copyWith(fontSize: 12, color: palette.muted),
                    ),
                  ),
                  const SizedBox(width: 6),
                  Text(
                    'Open',
                    style: LockinType.small(palette).copyWith(
                      fontSize: 12,
                      fontWeight: FontWeight.w600,
                      color: palette.accent,
                    ),
                  ),
                  const SizedBox(width: 2),
                  Icon(
                    Icons.chevron_right_rounded,
                    size: 16,
                    color: palette.accent,
                  ),
                ],
              ),
            ],
          ),
        ],
      ),
    );
  }
}
