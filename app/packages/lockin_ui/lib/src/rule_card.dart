import 'package:flutter/material.dart';

import 'colors.dart';
import 'lockin_card.dart';
import 'lockin_pill.dart';
import 'lockin_switch.dart';
import 'meta_line.dart';
import 'type.dart';
import 'usage_meter.dart';

class RuleDetail {
  const RuleDetail({required this.icon, required this.text});

  final IconData icon;
  final String text;
}

class RuleCard extends StatelessWidget {
  const RuleCard({
    super.key,
    required this.tag,
    required this.title,
    required this.details,
    required this.enabled,
    this.summary = '',
    this.tone = LockinTone.accent,
    this.status,
    this.onEnabled,
    this.onTap,
    this.meter,
    this.meterLabel,
    this.meterTrailing,
    this.warning = '',
    this.pending = false,
    this.rearmLabel,
  });

  final String tag;
  final String title;
  final String summary;
  final List<RuleDetail> details;
  final bool enabled;

  /// Colours the side bar and tag while the rule is on.
  final LockinTone tone;

  /// Short state at the end of the first detail line, like "Locked".
  final String? status;
  final ValueChanged<bool>? onEnabled;
  final VoidCallback? onTap;
  final double? meter;
  final String? meterLabel;
  final String? meterTrailing;

  /// One missing permission. Empty when the rule can run.
  final String warning;

  /// A protected change for this rule is still waiting.
  final bool pending;

  /// Scheduled auto-rearm badge when paused, e.g. "Rearms in 45m".
  final String? rearmLabel;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final fill = meter;
    final statusText = status;
    final rearmText = rearmLabel;
    return LockinCard(
      onTap: onTap,
      sideBar: enabled ? palette.tone(tone) : palette.line,
      padding: const EdgeInsets.fromLTRB(16, 11, 14, 13),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Row(
            children: [
              LockinPill(
                label: tag,
                tone: enabled ? tone : LockinTone.neutral,
                dot: true,
              ),
              if (pending) ...[
                const SizedBox(width: 8),
                const LockinPill(
                  label: 'Pending',
                  tone: LockinTone.info,
                  icon: Icons.hourglass_top_rounded,
                ),
              ],
              if (!enabled && rearmText != null) ...[
                const SizedBox(width: 8),
                LockinPill(
                  label: rearmText,
                  tone: LockinTone.accent,
                  icon: Icons.timer_outlined,
                ),
              ],
              const Spacer(),
              LockinSwitch(value: enabled, onChanged: onEnabled),
            ],
          ),
          const SizedBox(height: 6),
          Text(
            title,
            style: LockinType.title(palette).copyWith(
              fontSize: 16.5,
              fontWeight: FontWeight.w700,
              height: 1.24,
              color: enabled ? palette.text : palette.muted,
            ),
          ),
          if (summary.isNotEmpty) ...[
            const SizedBox(height: 3),
            Text(
              summary,
              style: LockinType.body(palette).copyWith(
                fontSize: 13.5,
                height: 1.34,
                color: enabled ? palette.muted : palette.faint,
              ),
            ),
          ],
          if (fill != null) ...[
            const SizedBox(height: 12),
            UsageMeter(
              value: fill,
              label: meterLabel,
              trailing: meterTrailing,
              color: enabled ? palette.tone(tone) : palette.faint,
            ),
          ],
          if (warning.isNotEmpty) ...[
            const SizedBox(height: 8),
            Text(
              warning,
              style: LockinType.body(palette).copyWith(color: palette.danger),
            ),
          ],
          if (details.isNotEmpty) ...[
            const SizedBox(height: 11),
            Divider(color: palette.line, height: 1),
            const SizedBox(height: 9),
            for (var i = 0; i < details.length; i++) ...[
              if (i > 0) const SizedBox(height: 6),
              Row(
                children: [
                  Expanded(
                    child: MetaLine(
                      icon: details[i].icon,
                      text: details[i].text,
                    ),
                  ),
                  if (i == 0 && statusText != null)
                    Text(
                      statusText.toUpperCase(),
                      style: LockinType.caption(palette).copyWith(
                        color: enabled ? palette.tone(tone) : palette.faint,
                      ),
                    ),
                ],
              ),
            ],
          ],
        ],
      ),
    );
  }
}
