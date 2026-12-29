import 'package:flutter/material.dart';

import 'section_label.dart';

/// Screen body list. Section labels get more room above than below.
class LockinList extends StatelessWidget {
  const LockinList({super.key, required this.children});

  final List<Widget> children;

  double _gapBefore(int index) {
    if (children[index] is SectionLabel) return 24;
    if (children[index - 1] is SectionLabel) return 10;
    return 12;
  }

  @override
  Widget build(BuildContext context) {
    return ListView(
      padding: const EdgeInsets.fromLTRB(20, 12, 20, 24),
      children: [
        for (var i = 0; i < children.length; i++) ...[
          if (i > 0) SizedBox(height: _gapBefore(i)),
          children[i],
        ],
      ],
    );
  }
}
