import 'package:flutter/material.dart';

import '../../../colors.dart';
import '../../../lockin_card.dart';
import '../../../type.dart';

/// Standard titled section card for the rule editor, optionally collapsible.
class EditorCard extends StatefulWidget {
  const EditorCard({
    super.key,
    required this.title,
    required this.child,
    this.trailing,
    this.headerAction,
    this.collapsible = false,
    this.initiallyExpanded = true,
  });

  final String title;
  final String? trailing;
  final Widget? headerAction;
  final bool collapsible;
  final bool initiallyExpanded;
  final Widget child;

  @override
  State<EditorCard> createState() => _EditorCardState();
}

class _EditorCardState extends State<EditorCard> {
  late bool _expanded;

  @override
  void initState() {
    super.initState();
    _expanded = widget.initiallyExpanded;
  }

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final trailing = widget.trailing;
    final headerAction = widget.headerAction;
    final expanded = !widget.collapsible || _expanded;

    final header = Row(
      crossAxisAlignment: CrossAxisAlignment.center,
      children: [
        Expanded(
          child: Text(
            widget.title.toUpperCase(),
            style: LockinType.caption(palette)
                .copyWith(color: palette.accent, letterSpacing: 1.2),
          ),
        ),
        if (trailing != null)
          Text(
            trailing,
            style: LockinType.small(palette).copyWith(
              fontSize: 12,
              fontWeight: FontWeight.w600,
              color: palette.muted,
            ),
          ),
        if (headerAction != null) ...[const SizedBox(width: 8), headerAction],
        if (widget.collapsible) ...[
          const SizedBox(width: 4),
          Icon(
            expanded ? Icons.expand_less_rounded : Icons.expand_more_rounded,
            size: 20,
            color: palette.muted,
          ),
        ],
      ],
    );

    return LockinCard(
      padding: const EdgeInsets.fromLTRB(14, 11, 14, 13),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          if (widget.collapsible)
            InkWell(
              onTap: () => setState(() => _expanded = !_expanded),
              borderRadius: BorderRadius.circular(LockinRadius.control),
              child: header,
            )
          else
            header,
          if (expanded) ...[const SizedBox(height: 9), widget.child],
        ],
      ),
    );
  }
}
