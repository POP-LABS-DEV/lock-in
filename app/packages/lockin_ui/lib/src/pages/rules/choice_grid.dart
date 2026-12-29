import 'package:flutter/material.dart';

/// Two-up grid where both cards in a row share the taller card's height.
class ChoiceGrid extends StatelessWidget {
  const ChoiceGrid({super.key, required this.children, this.gap = 10});

  final List<Widget> children;
  final double gap;

  @override
  Widget build(BuildContext context) {
    final rows = <Widget>[];
    for (var start = 0; start < children.length; start += 2) {
      if (rows.isNotEmpty) rows.add(SizedBox(height: gap));
      final hasPair = start + 1 < children.length;
      rows.add(
        IntrinsicHeight(
          child: Row(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              Expanded(child: children[start]),
              if (hasPair) ...[
                SizedBox(width: gap),
                Expanded(child: children[start + 1]),
              ],
            ],
          ),
        ),
      );
    }
    return Column(children: rows);
  }
}
