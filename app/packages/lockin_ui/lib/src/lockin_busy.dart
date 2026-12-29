import 'package:flutter/material.dart';

import 'colors.dart';
import 'type.dart';

/// A centered spinner and a short label for a rule screen that is still loading.
class LockinBusy extends StatelessWidget {
  const LockinBusy({super.key, required this.label});

  final String label;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    return Center(
      child: Column(
        mainAxisSize: MainAxisSize.min,
        children: [
          CircularProgressIndicator(color: palette.accent),
          const SizedBox(height: LockinSpace.md),
          Text(label, style: LockinType.body(palette)),
        ],
      ),
    );
  }
}
