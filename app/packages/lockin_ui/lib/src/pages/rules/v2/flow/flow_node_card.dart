import 'package:flutter/material.dart';

import '../../../../colors.dart';
import '../../../../lockin_card.dart';
import '../../../../lockin_pill.dart';
import '../../../../type.dart';
import '../models/rule_flow_node.dart';

/// Visual block card rendered on the Advanced Flow Canvas.
///
/// Uses Lock-In's `LockinCard` (`sideBar` + `glow`), icon badge, category pill,
/// hover highlight, and warning tooltips so every block feels sharp on desktop and mobile.
class FlowNodeCard extends StatefulWidget {
  const FlowNodeCard({
    super.key,
    required this.node,
    required this.selected,
    required this.onTap,
    this.isDestination = false,
    this.dimmed = false,
  });

  final FlowNode node;
  final bool selected;
  final VoidCallback? onTap;
  final bool isDestination;
  final bool dimmed;

  @override
  State<FlowNodeCard> createState() => _FlowNodeCardState();
}

class _FlowNodeCardState extends State<FlowNodeCard> {
  var _hovered = false;

  @override
  Widget build(BuildContext context) => Semantics(
    selected: widget.selected,
    enabled: widget.onTap != null,
    hint: widget.isDestination ? 'Connect here' : null,
    child: MouseRegion(
      cursor: widget.onTap != null
          ? SystemMouseCursors.click
          : SystemMouseCursors.basic,
      onEnter: (_) => setState(() => _hovered = true),
      onExit: (_) => setState(() => _hovered = false),
      child: Opacity(
        opacity: (widget.dimmed || widget.node.disabled) ? 0.48 : 1,
        child: _buildCard(context),
      ),
    ),
  );

  Widget _buildCard(BuildContext context) {
    final palette = LockinPalette.of(context);
    final node = widget.node;
    final accent = node.disabled ? palette.muted : palette.tone(node.tone);
    final outline = widget.isDestination
        ? palette.info
        : widget.selected
        ? palette.text
        : (_hovered ? accent.withValues(alpha: 0.72) : null);

    if (node.isLogicPill) {
      return Material(
        color: node.disabled ? palette.surfaceHigh : palette.accent,
        borderRadius: BorderRadius.circular(LockinRadius.pill),
        elevation: 0,
        child: InkWell(
          onTap: widget.onTap,
          borderRadius: BorderRadius.circular(LockinRadius.pill),
          child: Container(
            alignment: Alignment.center,
            padding: const EdgeInsets.symmetric(horizontal: 14),
            decoration: BoxDecoration(
              borderRadius: BorderRadius.circular(LockinRadius.pill),
              border: outline != null
                  ? Border.all(color: outline, width: 2)
                  : (node.disabled ? Border.all(color: palette.line) : null),
              boxShadow: node.disabled
                  ? null
                  : [
                      BoxShadow(
                        color: palette.accent.withValues(
                          alpha: _hovered || widget.selected ? 0.34 : 0.22,
                        ),
                        blurRadius: _hovered || widget.selected ? 18 : 14,
                        offset: const Offset(0, 4),
                      ),
                    ],
            ),
            child: Text(
              node.disabled ? '${node.title} · Off' : node.title,
              maxLines: 1,
              overflow: TextOverflow.ellipsis,
              style: LockinType.small(palette).copyWith(
                fontSize: 13,
                fontWeight: FontWeight.w700,
                letterSpacing: 0.35,
                color: node.disabled ? palette.muted : palette.onAccent,
              ),
            ),
          ),
        ),
      );
    }

    return DecoratedBox(
      decoration: BoxDecoration(
        borderRadius: BorderRadius.circular(LockinRadius.card),
        boxShadow: widget.selected || _hovered
            ? [
                BoxShadow(
                  color: accent.withValues(
                    alpha: widget.selected ? 0.20 : 0.10,
                  ),
                  blurRadius: widget.selected ? 18 : 12,
                  spreadRadius: widget.selected ? 2 : 0,
                ),
              ]
            : null,
      ),
      child: LockinCard(
        onTap: widget.onTap,
        sideBar: accent,
        glow: accent,
        borderColor: outline ?? palette.line,
        padding: const EdgeInsets.fromLTRB(14, 11, 12, 11),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          mainAxisAlignment: MainAxisAlignment.center,
          children: [
            Row(
              children: [
                Expanded(
                  child: Align(
                    alignment: Alignment.centerLeft,
                    child: LockinPill(
                      label: node.categoryBadge,
                      tone: node.disabled ? LockinTone.neutral : node.tone,
                      dot: !node.disabled,
                    ),
                  ),
                ),
                const SizedBox(width: 6),
                if (widget.isDestination)
                  Icon(Icons.link_rounded, size: 18, color: palette.info)
                else if (node.disabled)
                  const LockinPill(label: 'Disabled', tone: LockinTone.neutral)
                else if (node.warning.isNotEmpty)
                  Tooltip(
                    message: node.warning,
                    child: Icon(
                      Icons.error_outline_rounded,
                      size: 16,
                      color: palette.danger,
                    ),
                  ),
              ],
            ),
            const SizedBox(height: 8),
            Row(
              children: [
                Container(
                  width: 30,
                  height: 30,
                  decoration: BoxDecoration(
                    color: accent.withValues(alpha: 0.14),
                    borderRadius: BorderRadius.circular(8),
                  ),
                  child: Icon(node.icon, size: 16, color: accent),
                ),
                const SizedBox(width: 10),
                Expanded(
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      Text(
                        node.title,
                        maxLines: 1,
                        overflow: TextOverflow.ellipsis,
                        style: LockinType.title(palette).copyWith(
                          fontSize: 15,
                          fontWeight: FontWeight.w700,
                          height: 1.2,
                        ),
                      ),
                      const SizedBox(height: 2),
                      Text(
                        node.summary,
                        maxLines: 1,
                        overflow: TextOverflow.ellipsis,
                        style: LockinType.small(palette).copyWith(
                          fontSize: 12.2,
                          color: palette.muted,
                          height: 1.25,
                        ),
                      ),
                    ],
                  ),
                ),
              ],
            ),
          ],
        ),
      ),
    );
  }
}
