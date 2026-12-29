import 'package:flutter/material.dart';

import '../../../colors.dart';
import '../../../lockin_card.dart';
import '../../../lockin_pill.dart';
import '../../../type.dart';
import 'preview_timeline.dart';
import 'rule_preview_view.dart';

/// Docked live verdict strip shown above the editor footer buttons.
class PreviewStrip extends StatelessWidget {
  const PreviewStrip({
    super.key,
    required this.view,
    required this.onOpen,
    this.onOpenUseForMinutes,
    this.showEmpty = false,
  });

  final RulePreviewView? view;
  final VoidCallback onOpen;
  final VoidCallback? onOpenUseForMinutes;
  final bool showEmpty;

  @override
  Widget build(BuildContext context) {
    final current = view;
    if (current == null && !showEmpty) {
      return const SizedBox.shrink();
    }
    final palette = LockinPalette.of(context);
    final openUseForMin = onOpenUseForMinutes ?? onOpen;

    if (current == null) {
      return Padding(
        padding: const EdgeInsets.only(bottom: LockinSpace.sm),
        child: LockinCard(
          key: const Key('preview-strip'),
          onTap: onOpen,
          color: palette.tint(palette.accent, 0.06),
          borderColor: palette.accent.withValues(alpha: 0.28),
          padding: const EdgeInsets.fromLTRB(12, 10, 12, 10),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            mainAxisSize: MainAxisSize.min,
            children: [
              Row(
                children: [
                  Icon(Icons.insights_rounded, size: 17, color: palette.accent),
                  const SizedBox(width: LockinSpace.sm),
                  Expanded(
                    child: Text(
                      'Rule Simulator',
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                      style: LockinType.title(
                        palette,
                      ).copyWith(fontSize: 13.5, fontWeight: FontWeight.w700),
                    ),
                  ),
                ],
              ),
              const SizedBox(height: LockinSpace.sm),
              _StripActionsRow(
                palette: palette,
                accentColor: palette.accent,
                onOpenUseForMin: openUseForMin,
                onOpenSimulate: onOpen,
              ),
            ],
          ),
        ),
      );
    }

    final verdictColor = previewVerdictColor(palette, current.verdict);
    final diff = current.diff;
    final boundary = current.nextBoundary;
    final hasBoundary = boundary != null && boundary.isNotEmpty;
    final hasDiff = diff != null && diff.hasDifference;

    return Padding(
      padding: const EdgeInsets.only(bottom: LockinSpace.sm),
      child: LockinCard(
        key: const Key('preview-strip'),
        onTap: onOpen,
        color: palette.tint(verdictColor, 0.08),
        borderColor: verdictColor.withValues(alpha: 0.35),
        padding: const EdgeInsets.fromLTRB(12, 10, 12, 10),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          mainAxisSize: MainAxisSize.min,
          children: [
            Row(
              crossAxisAlignment: CrossAxisAlignment.center,
              children: [
                _VerdictDot(color: verdictColor),
                const SizedBox(width: LockinSpace.sm),
                Expanded(
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    mainAxisSize: MainAxisSize.min,
                    children: [
                      Text(
                        current.headline,
                        maxLines: 2,
                        overflow: TextOverflow.ellipsis,
                        style: LockinType.title(
                          palette,
                        ).copyWith(fontSize: 13.5, fontWeight: FontWeight.w700),
                      ),
                      if (hasBoundary || hasDiff) ...[
                        const SizedBox(height: 3),
                        Wrap(
                          spacing: LockinSpace.sm,
                          runSpacing: 4,
                          crossAxisAlignment: WrapCrossAlignment.center,
                          children: [
                            if (hasBoundary)
                              Text(
                                boundary,
                                maxLines: 1,
                                overflow: TextOverflow.ellipsis,
                                style: LockinType.small(palette),
                              ),
                            if (hasDiff)
                              LockinPill(
                                label:
                                    '${diff.draftBlocks}× vs ${diff.savedBlocks}× saved',
                                tone: LockinTone.accent,
                              ),
                          ],
                        ),
                      ],
                    ],
                  ),
                ),
              ],
            ),
            const SizedBox(height: LockinSpace.sm),
            _StripActionsRow(
              palette: palette,
              accentColor: verdictColor,
              onOpenUseForMin: openUseForMin,
              onOpenSimulate: onOpen,
            ),
          ],
        ),
      ),
    );
  }
}

class _VerdictDot extends StatelessWidget {
  const _VerdictDot({required this.color});

  final Color color;

  @override
  Widget build(BuildContext context) {
    return Container(
      width: 14,
      height: 14,
      alignment: Alignment.center,
      decoration: BoxDecoration(
        color: color.withValues(alpha: 0.2),
        shape: BoxShape.circle,
      ),
      child: Container(
        width: 8,
        height: 8,
        decoration: BoxDecoration(color: color, shape: BoxShape.circle),
      ),
    );
  }
}

class _StripActionsRow extends StatelessWidget {
  const _StripActionsRow({
    required this.palette,
    required this.accentColor,
    required this.onOpenUseForMin,
    required this.onOpenSimulate,
  });

  final LockinPalette palette;
  final Color accentColor;
  final VoidCallback onOpenUseForMin;
  final VoidCallback onOpenSimulate;

  @override
  Widget build(BuildContext context) {
    return Row(
      mainAxisAlignment: MainAxisAlignment.spaceBetween,
      children: [
        _StripActionPill(
          key: const Key('preview-strip-use-for-min'),
          palette: palette,
          label: 'Use for min',
          leadingIcon: Icons.timer_outlined,
          onTap: onOpenUseForMin,
        ),
        _StripActionPill(
          key: const Key('preview-strip-simulate'),
          palette: palette,
          label: 'Simulate',
          trailingIcon: Icons.keyboard_arrow_up_rounded,
          accentColor: accentColor,
          onTap: onOpenSimulate,
        ),
      ],
    );
  }
}

class _StripActionPill extends StatelessWidget {
  const _StripActionPill({
    super.key,
    required this.palette,
    required this.label,
    required this.onTap,
    this.leadingIcon,
    this.trailingIcon,
    this.accentColor,
  });

  final LockinPalette palette;
  final String label;
  final VoidCallback onTap;
  final IconData? leadingIcon;
  final IconData? trailingIcon;
  final Color? accentColor;

  @override
  Widget build(BuildContext context) {
    final accent = accentColor;
    final border = accent == null
        ? palette.line
        : accent.withValues(alpha: 0.45);
    final fill = accent == null
        ? palette.surfaceHigh
        : palette.tint(accent, 0.14);
    return Material(
      color: fill,
      shape: RoundedRectangleBorder(
        borderRadius: BorderRadius.circular(LockinRadius.pill),
        side: BorderSide(color: border),
      ),
      clipBehavior: Clip.antiAlias,
      child: InkWell(
        onTap: onTap,
        child: Padding(
          padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 5),
          child: Row(
            mainAxisSize: MainAxisSize.min,
            children: [
              if (leadingIcon != null) ...[
                Icon(leadingIcon, size: 13.5, color: palette.accent),
                const SizedBox(width: 4),
              ],
              Text(
                label,
                style: LockinType.small(palette).copyWith(
                  color: palette.text,
                  fontSize: 11.5,
                  fontWeight: FontWeight.w600,
                ),
              ),
              if (trailingIcon != null) ...[
                const SizedBox(width: 2),
                Icon(trailingIcon, size: 15, color: palette.text),
              ],
            ],
          ),
        ),
      ),
    );
  }
}
