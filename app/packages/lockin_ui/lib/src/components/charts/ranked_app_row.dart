import 'dart:typed_data';

import 'package:flutter/material.dart';

import '../../colors.dart';
import '../../pages/rules/target_icon.dart';
import '../../type.dart';
import 'duration_label.dart';

/// Data-dense ranked app usage row with real launcher icon, opens/category
/// metadata, optional block badge, tabular duration/share, and proportion bar.
class RankedAppRow extends StatelessWidget {
  const RankedAppRow({
    super.key,
    required this.name,
    required this.foregroundMs,
    required this.share,
    this.icon = Icons.apps_outlined,
    this.image,
    this.opens = 0,
    this.blocks = 0,
    this.category,
    this.hasRule = false,
    this.barColor,
    this.onTap,
  });

  final String name;
  final int foregroundMs;

  /// Relative share in `[0, 1]` used for the horizontal bar and `%` readout.
  final double share;
  final IconData icon;
  final Uint8List? image;
  final int opens;
  final int blocks;
  final String? category;
  final bool hasRule;
  final Color? barColor;
  final VoidCallback? onTap;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final fill = barColor ?? (blocks > 0 ? palette.danger : palette.accent);
    final barFactor = share.clamp(0.0, 1.0);
    final meta = _metaLine();

    return Material(
      color: Colors.transparent,
      child: InkWell(
        onTap: onTap,
        child: Padding(
          padding: const EdgeInsets.symmetric(horizontal: 14, vertical: 11),
          child: Row(
            crossAxisAlignment: CrossAxisAlignment.center,
            children: [
              Stack(
                clipBehavior: Clip.none,
                children: [
                  TargetIcon(name: name, image: image, icon: icon, size: 38),
                  if (hasRule)
                    Positioned(
                      right: -3,
                      bottom: -3,
                      child: Container(
                        width: 15,
                        height: 15,
                        decoration: BoxDecoration(
                          color: palette.surface,
                          shape: BoxShape.circle,
                          border: Border.all(
                            color: palette.accent.withValues(alpha: 0.7),
                            width: 1,
                          ),
                        ),
                        alignment: Alignment.center,
                        child: Icon(
                          Icons.shield_rounded,
                          size: 9,
                          color: palette.accent,
                        ),
                      ),
                    ),
                ],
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
                            name,
                            maxLines: 1,
                            overflow: TextOverflow.ellipsis,
                            style: LockinType.title(palette)
                                .copyWith(fontSize: 14.5, height: 1.2),
                          ),
                        ),
                        const SizedBox(width: 8),
                        Text(
                          formatDurationMs(foregroundMs),
                          style: LockinType.title(palette).copyWith(
                            fontSize: 14,
                            fontWeight: FontWeight.w700,
                            fontFeatures: const [FontFeature.tabularFigures()],
                          ),
                        ),
                      ],
                    ),
                    const SizedBox(height: 3),
                    Row(
                      children: [
                        Expanded(
                          child: Row(
                            children: [
                              if (meta.isNotEmpty)
                                Flexible(
                                  child: Text(
                                    meta,
                                    maxLines: 1,
                                    overflow: TextOverflow.ellipsis,
                                    style: LockinType.small(palette).copyWith(
                                      fontSize: 11.5,
                                      color: palette.faint,
                                    ),
                                  ),
                                ),
                              if (blocks > 0) ...[
                                if (meta.isNotEmpty) const SizedBox(width: 6),
                                Container(
                                  padding: const EdgeInsets.symmetric(
                                    horizontal: 6,
                                    vertical: 1.5,
                                  ),
                                  decoration: BoxDecoration(
                                    color: palette.danger.withValues(
                                      alpha: 0.14,
                                    ),
                                    borderRadius: BorderRadius.circular(
                                      LockinRadius.pill,
                                    ),
                                  ),
                                  child: Text(
                                    '$blocks ${blocks == 1 ? 'block' : 'blocks'}',
                                    style: LockinType.small(palette).copyWith(
                                      fontSize: 10.5,
                                      fontWeight: FontWeight.w700,
                                      color: palette.danger,
                                      fontFeatures: const [
                                        FontFeature.tabularFigures(),
                                      ],
                                    ),
                                  ),
                                ),
                              ],
                            ],
                          ),
                        ),
                        const SizedBox(width: 8),
                        Text(
                          formatSharePercent(share),
                          style: LockinType.small(palette).copyWith(
                            fontSize: 11,
                            color: palette.faint,
                            fontFeatures: const [FontFeature.tabularFigures()],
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
                              widthFactor: barFactor.clamp(0.02, 1.0),
                              heightFactor: 1,
                              child: DecoratedBox(
                                decoration: BoxDecoration(
                                  gradient: LinearGradient(
                                    colors: [
                                      fill.withValues(alpha: 0.65),
                                      fill,
                                    ],
                                  ),
                                  borderRadius: BorderRadius.circular(
                                    LockinRadius.pill,
                                  ),
                                ),
                              ),
                            ),
                          ),
                        ),
                      ),
                    ),
                  ],
                ),
              ),
              if (onTap != null) ...[
                const SizedBox(width: 6),
                Icon(
                  Icons.chevron_right_rounded,
                  size: 18,
                  color: palette.faint,
                ),
              ],
            ],
          ),
        ),
      ),
    );
  }

  String _metaLine() {
    final parts = <String>[];
    final cat = category?.trim();
    if (cat != null && cat.isNotEmpty) parts.add(cat);
    if (opens > 0) {
      parts.add('$opens ${opens == 1 ? 'open' : 'opens'}');
      final avgMs = foregroundMs ~/ opens;
      if (avgMs >= 60000) {
        parts.add('${formatDurationMs(avgMs)} avg');
      }
    }
    return parts.join(' · ');
  }
}
