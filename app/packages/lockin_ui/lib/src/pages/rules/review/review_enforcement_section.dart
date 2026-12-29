import 'package:flutter/material.dart';

import '../../../colors.dart';
import '../../../lockin_card.dart';
import '../../../lockin_pill.dart';
import '../../../type.dart';
import '../review_week.dart';
import '../target_icon.dart';

/// Compact enforcement summary combining rule triggers (with app icons),
/// pass grants, and why-prompt responses.
class ReviewEnforcementSection extends StatelessWidget {
  const ReviewEnforcementSection({
    super.key,
    required this.fires,
    required this.grants,
    required this.why,
  });

  final List<FireEntry> fires;
  final List<GrantEntry> grants;
  final List<String> why;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    if (fires.isEmpty && grants.isEmpty && why.isEmpty) {
      return const SizedBox.shrink();
    }
    final maxHits = fires.fold<int>(
      1,
      (m, f) => (f.blocks + f.frictions) > m ? (f.blocks + f.frictions) : m,
    );

    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        if (fires.isNotEmpty)
          LockinCard(
            padding: EdgeInsets.zero,
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                Padding(
                  padding: const EdgeInsets.fromLTRB(14, 13, 14, 10),
                  child: Row(
                    children: [
                      Expanded(
                        child: Text(
                          'Rule Triggers',
                          style: LockinType.title(palette)
                              .copyWith(fontSize: 15),
                        ),
                      ),
                      LockinPill(
                        label:
                            '${fires.fold<int>(0, (s, f) => s + f.blocks)} blocks',
                        tone: LockinTone.danger,
                        dot: true,
                      ),
                    ],
                  ),
                ),
                Divider(height: 1, color: palette.line),
                for (var i = 0; i < fires.length; i++) ...[
                  if (i > 0)
                    Divider(
                      height: 1,
                      indent: 58,
                      endIndent: 14,
                      color: palette.line.withValues(alpha: 0.7),
                    ),
                  _FireRow(
                    fire: fires[i],
                    ratio: (fires[i].blocks + fires[i].frictions) / maxHits,
                    palette: palette,
                  ),
                ],
              ],
            ),
          ),
        if (grants.isNotEmpty || why.isNotEmpty) ...[
          if (fires.isNotEmpty) const SizedBox(height: 12),
          LockinCard(
            padding: EdgeInsets.zero,
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                if (grants.isNotEmpty) ...[
                  Padding(
                    padding: const EdgeInsets.fromLTRB(14, 13, 14, 10),
                    child: Row(
                      children: [
                        Expanded(
                          child: Text(
                            'Passes & Grants',
                            style: LockinType.title(palette)
                                .copyWith(fontSize: 15),
                          ),
                        ),
                        LockinPill(
                          label: '${grants.length}',
                          tone: LockinTone.info,
                        ),
                      ],
                    ),
                  ),
                  Divider(height: 1, color: palette.line),
                  for (var i = 0; i < grants.length; i++) ...[
                    if (i > 0)
                      Divider(
                        height: 1,
                        indent: 48,
                        endIndent: 14,
                        color: palette.line.withValues(alpha: 0.7),
                      ),
                    Padding(
                      padding: const EdgeInsets.symmetric(
                        horizontal: 14,
                        vertical: 10,
                      ),
                      child: Row(
                        children: [
                          Container(
                            width: 28,
                            height: 28,
                            alignment: Alignment.center,
                            decoration: BoxDecoration(
                              color: palette.tint(palette.info, 0.14),
                              borderRadius: BorderRadius.circular(8),
                            ),
                            child: Icon(
                              Icons.vpn_key_outlined,
                              size: 15,
                              color: palette.info,
                            ),
                          ),
                          const SizedBox(width: 10),
                          Expanded(
                            child: Text(
                              grants[i].reason,
                              style: LockinType.title(palette)
                                  .copyWith(fontSize: 14),
                            ),
                          ),
                          if (grants[i].when.isNotEmpty) ...[
                            const SizedBox(width: 8),
                            Text(
                              grants[i].when,
                              style: LockinType.small(palette).copyWith(
                                fontSize: 11.5,
                                color: palette.faint,
                                fontFeatures: const [
                                  FontFeature.tabularFigures(),
                                ],
                              ),
                            ),
                          ],
                        ],
                      ),
                    ),
                  ],
                ],
                if (why.isNotEmpty) ...[
                  if (grants.isNotEmpty)
                    Divider(height: 1, color: palette.line),
                  Padding(
                    padding: const EdgeInsets.fromLTRB(14, 12, 14, 14),
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: [
                        Text(
                          'WHY PROMPTS',
                          style: LockinType.caption(palette)
                              .copyWith(fontSize: 10),
                        ),
                        const SizedBox(height: 8),
                        Wrap(
                          spacing: 8,
                          runSpacing: 8,
                          children: [
                            for (final answer in why)
                              Container(
                                padding: const EdgeInsets.symmetric(
                                  horizontal: 10,
                                  vertical: 6,
                                ),
                                decoration: BoxDecoration(
                                  color: palette.surfaceHigh,
                                  borderRadius: BorderRadius.circular(10),
                                  border: Border.all(color: palette.line),
                                ),
                                child: Text(
                                  answer,
                                  style: LockinType.small(palette).copyWith(
                                    color: palette.text,
                                    fontSize: 12.5,
                                  ),
                                ),
                              ),
                          ],
                        ),
                      ],
                    ),
                  ),
                ],
              ],
            ),
          ),
        ],
      ],
    );
  }
}

class _FireRow extends StatelessWidget {
  const _FireRow({
    required this.fire,
    required this.ratio,
    required this.palette,
  });

  final FireEntry fire;
  final double ratio;
  final LockinPalette palette;

  @override
  Widget build(BuildContext context) {
    final subtitle =
        '${fire.blocks == 1 ? '1 block' : '${fire.blocks} blocks'}, '
        '${fire.frictions == 1 ? '1 friction' : '${fire.frictions} frictions'}';
    return Padding(
      padding: const EdgeInsets.symmetric(horizontal: 14, vertical: 11),
      child: Row(
        children: [
          TargetIcon(
            name: fire.title,
            image: fire.image,
            icon: fire.icon,
            size: 34,
          ),
          const SizedBox(width: 10),
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Row(
                  children: [
                    Expanded(
                      child: Text(
                        fire.title,
                        maxLines: 1,
                        overflow: TextOverflow.ellipsis,
                        style: LockinType.title(palette)
                            .copyWith(fontSize: 14.5),
                      ),
                    ),
                    if (fire.blocks > 0) ...[
                      const SizedBox(width: 6),
                      LockinPill(
                        label: '${fire.blocks}',
                        tone: LockinTone.danger,
                      ),
                    ],
                    if (fire.frictions > 0) ...[
                      const SizedBox(width: 4),
                      LockinPill(
                        label: '${fire.frictions}',
                        tone: LockinTone.accent,
                      ),
                    ],
                  ],
                ),
                const SizedBox(height: 2),
                Text(
                  subtitle,
                  style: LockinType.small(palette)
                      .copyWith(fontSize: 11.5, color: palette.faint),
                ),
                const SizedBox(height: 6),
                ClipRRect(
                  borderRadius: BorderRadius.circular(LockinRadius.pill),
                  child: SizedBox(
                    height: 3.5,
                    child: ColoredBox(
                      color: palette.surfaceHigh,
                      child: Align(
                        alignment: Alignment.centerLeft,
                        child: FractionallySizedBox(
                          widthFactor: ratio.clamp(0.08, 1.0),
                          heightFactor: 1,
                          child: ColoredBox(color: palette.danger),
                        ),
                      ),
                    ),
                  ),
                ),
              ],
            ),
          ),
        ],
      ),
    );
  }
}

/// Suggested quota limits proposed from usage, displaying real app icons.
class ReviewSuggestionsCard extends StatelessWidget {
  const ReviewSuggestionsCard({
    super.key,
    required this.suggestions,
    this.onSuggestion,
  });

  final List<SuggestionEntry> suggestions;
  final ValueChanged<String>? onSuggestion;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    if (suggestions.isEmpty) return const SizedBox.shrink();
    return LockinCard(
      padding: EdgeInsets.zero,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Padding(
            padding: const EdgeInsets.fromLTRB(14, 13, 14, 10),
            child: Row(
              children: [
                Expanded(
                  child: Text(
                    'Suggested Limits',
                    style: LockinType.title(palette).copyWith(fontSize: 15),
                  ),
                ),
                LockinPill(label: 'Review & add', tone: LockinTone.accent),
              ],
            ),
          ),
          Divider(height: 1, color: palette.line),
          for (var i = 0; i < suggestions.length; i++) ...[
            if (i > 0)
              Divider(
                height: 1,
                indent: 58,
                endIndent: 14,
                color: palette.line.withValues(alpha: 0.7),
              ),
            Material(
              color: Colors.transparent,
              child: InkWell(
                onTap: onSuggestion == null
                    ? null
                    : () => onSuggestion!(suggestions[i].id),
                child: Padding(
                  padding: const EdgeInsets.symmetric(
                    horizontal: 14,
                    vertical: 11,
                  ),
                  child: Row(
                    children: [
                      TargetIcon(
                        name: suggestions[i].title,
                        image: suggestions[i].image,
                        icon: suggestions[i].icon,
                        size: 36,
                      ),
                      const SizedBox(width: 11),
                      Expanded(
                        child: Column(
                          crossAxisAlignment: CrossAxisAlignment.start,
                          children: [
                            Text(
                              suggestions[i].title,
                              maxLines: 1,
                              overflow: TextOverflow.ellipsis,
                              style: LockinType.title(palette)
                                  .copyWith(fontSize: 14.5),
                            ),
                            const SizedBox(height: 2),
                            Text(
                              suggestions[i].detail,
                              maxLines: 2,
                              overflow: TextOverflow.ellipsis,
                              style: LockinType.small(palette)
                                  .copyWith(fontSize: 12),
                            ),
                          ],
                        ),
                      ),
                      const SizedBox(width: 8),
                      LockinPill(
                        label: 'Add',
                        icon: Icons.add_rounded,
                        tone: LockinTone.accent,
                      ),
                    ],
                  ),
                ),
              ),
            ),
          ],
        ],
      ),
    );
  }
}
