import 'package:flutter/material.dart';

import '../../../../colors.dart';
import '../../../../type.dart';

/// Top bar outline button (e.g. `Simulate`) shared by mobile & desktop headers.
class FlowHeaderOutlineButton extends StatelessWidget {
  const FlowHeaderOutlineButton({
    super.key,
    required this.icon,
    required this.label,
    required this.onTap,
  });

  final IconData icon;
  final String label;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    return Material(
      color: palette.surface,
      shape: RoundedRectangleBorder(
        borderRadius: BorderRadius.circular(LockinRadius.pill),
        side: BorderSide(color: palette.line),
      ),
      clipBehavior: Clip.antiAlias,
      child: InkWell(
        onTap: onTap,
        child: Padding(
          padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 7),
          child: Row(
            mainAxisSize: MainAxisSize.min,
            children: [
              Icon(icon, size: 15, color: palette.accent),
              const SizedBox(width: 6),
              Text(
                label,
                style: LockinType.small(palette).copyWith(
                  fontSize: 13,
                  fontWeight: FontWeight.w600,
                  color: palette.text,
                ),
              ),
            ],
          ),
        ),
      ),
    );
  }
}

/// Top bar warm-sand filled action button (`Save` / `Save Rule`).
class FlowHeaderAccentButton extends StatelessWidget {
  const FlowHeaderAccentButton({
    super.key,
    required this.label,
    required this.onTap,
  });

  final String label;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    return Material(
      color: palette.accent,
      borderRadius: BorderRadius.circular(LockinRadius.pill),
      clipBehavior: Clip.antiAlias,
      child: InkWell(
        onTap: onTap,
        child: Padding(
          padding: const EdgeInsets.symmetric(horizontal: 15, vertical: 8),
          child: Text(
            label,
            style: LockinType.small(palette).copyWith(
              fontSize: 13.5,
              fontWeight: FontWeight.w700,
              color: palette.onAccent,
            ),
          ),
        ),
      ),
    );
  }
}

/// Subtle prompt shown when an Advanced Flow simplifies cleanly to Basic Mode.
class FlowSimplifyBanner extends StatelessWidget {
  const FlowSimplifyBanner({super.key, required this.onConvert});

  final VoidCallback onConvert;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    return Container(
      padding: const EdgeInsets.symmetric(horizontal: 14, vertical: 8),
      decoration: BoxDecoration(
        color: palette.surface,
        borderRadius: BorderRadius.circular(12),
        border: Border.all(color: palette.line),
      ),
      child: Row(
        children: [
          Expanded(
            child: Text(
              'This flow fits Basic mode.',
              style: LockinType.small(palette).copyWith(fontSize: 13),
            ),
          ),
          TextButton(
            onPressed: onConvert,
            style: TextButton.styleFrom(
              foregroundColor: palette.accent,
              padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 2),
              minimumSize: Size.zero,
              tapTargetSize: MaterialTapTargetSize.shrinkWrap,
            ),
            child: const Text('Convert to Basic'),
          ),
        ],
      ),
    );
  }
}

/// Floating bottom zoom/fit pill and `+ Add Block` CTA on the Flow Canvas.
class FlowFloatingToolbar extends StatelessWidget {
  const FlowFloatingToolbar({
    super.key,
    required this.zoom,
    required this.onResetZoom,
    this.onResetOneToOne,
    required this.onZoomOut,
    required this.onZoomIn,
    required this.onAddBlock,
  });

  final double zoom;
  final VoidCallback onResetZoom;
  final VoidCallback? onResetOneToOne;
  final VoidCallback onZoomOut;
  final VoidCallback onZoomIn;
  final VoidCallback? onAddBlock;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final compactIconStyle = IconButton.styleFrom(
      tapTargetSize: MaterialTapTargetSize.shrinkWrap,
      minimumSize: const Size(28, 28),
      fixedSize: const Size(28, 28),
      padding: EdgeInsets.zero,
    );
    return Row(
      children: [
        Container(
          padding: const EdgeInsets.symmetric(horizontal: 6, vertical: 4),
          decoration: BoxDecoration(
            color: palette.surface,
            borderRadius: BorderRadius.circular(LockinRadius.pill),
            border: Border.all(color: palette.line),
          ),
          child: Row(
            mainAxisSize: MainAxisSize.min,
            children: [
              IconButton(
                key: const Key('flow-fit-view'),
                tooltip: 'Fit flow to view',
                style: compactIconStyle,
                onPressed: onResetZoom,
                icon: Icon(
                  Icons.center_focus_weak_rounded,
                  size: 16,
                  color: palette.muted,
                ),
              ),
              Container(width: 1, height: 14, color: palette.line),
              IconButton(
                tooltip: 'Zoom out',
                style: compactIconStyle,
                onPressed: onZoomOut,
                icon: Icon(
                  Icons.remove_rounded,
                  size: 16,
                  color: palette.muted,
                ),
              ),
              Tooltip(
                message: 'Reset to 100%',
                child: InkWell(
                  onTap: onResetOneToOne ?? onResetZoom,
                  borderRadius: BorderRadius.circular(6),
                  child: Padding(
                    padding: const EdgeInsets.symmetric(
                      horizontal: 4,
                      vertical: 2,
                    ),
                    child: Text(
                      '${(zoom * 100).round()}%',
                      style: LockinType.small(palette).copyWith(
                        fontSize: 12,
                        color: palette.text,
                        fontWeight: FontWeight.w600,
                        fontFeatures: const [FontFeature.tabularFigures()],
                      ),
                    ),
                  ),
                ),
              ),
              IconButton(
                tooltip: 'Zoom in',
                style: compactIconStyle,
                onPressed: onZoomIn,
                icon: Icon(Icons.add_rounded, size: 16, color: palette.muted),
              ),
            ],
          ),
        ),
        const Spacer(),
        if (onAddBlock != null)
          Material(
            color: palette.accent,
            borderRadius: BorderRadius.circular(LockinRadius.pill),
            clipBehavior: Clip.antiAlias,
            child: InkWell(
              key: const Key('flow-add-block'),
              onTap: onAddBlock,
              child: Padding(
                padding: const EdgeInsets.symmetric(
                  horizontal: 14,
                  vertical: 10,
                ),
                child: Row(
                  mainAxisSize: MainAxisSize.min,
                  children: [
                    Icon(Icons.add_rounded, size: 18, color: palette.onAccent),
                    const SizedBox(width: 6),
                    Text(
                      'Add Block',
                      style: LockinType.body(palette).copyWith(
                        color: palette.onAccent,
                        fontWeight: FontWeight.w700,
                      ),
                    ),
                  ],
                ),
              ),
            ),
          ),
      ],
    );
  }
}
