import 'package:flutter/material.dart';

import '../colors.dart';
import '../type.dart';

/// A control this phone cannot run. The label stays where it was, the control
/// grays out, and one short reason sits underneath.
class DisabledRow extends StatelessWidget {
  const DisabledRow({super.key, required this.child, required this.reason});

  /// The row or picker to gray out. It stops taking taps.
  ///
  /// shortcut: inside a `LockinGroup` the hairline above this row starts at the
  /// card edge, not past the icon, because `LockinGroup._inset` only knows
  /// `GroupRow`. Fix it there if it ever matters.
  final Widget child;

  final String reason;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        AbsorbPointer(child: Opacity(opacity: 0.55, child: child)),
        const SizedBox(height: 6),
        Padding(
          padding: const EdgeInsets.symmetric(horizontal: LockinSpace.lg),
          child: Text(
            reason,
            style: LockinType.small(palette).copyWith(color: palette.faint),
          ),
        ),
      ],
    );
  }
}
