import 'package:flutter/material.dart';

import '../../colors.dart';
import '../../lockin_card.dart';
import '../../lockin_chip.dart';
import '../../type.dart';

/// A step that can sit on one unlock way.
enum UnlockWayKind { passphrase, sentence, random, buddy, biometric }

/// One chip on a way. [onTap] null leaves it visible and not tappable.
class UnlockWayChipSpec {
  const UnlockWayChipSpec({
    required this.kind,
    required this.selected,
    this.onTap,
  });

  final UnlockWayKind kind;
  final bool selected;
  final VoidCallback? onTap;
}

String unlockWayLabel(UnlockWayKind kind) {
  return switch (kind) {
    UnlockWayKind.passphrase => 'Passphrase',
    UnlockWayKind.sentence => 'Custom text',
    UnlockWayKind.random => 'Random',
    UnlockWayKind.buddy => 'Buddy',
    UnlockWayKind.biometric => 'Device lock',
  };
}

IconData unlockWayIcon(UnlockWayKind kind) {
  return switch (kind) {
    UnlockWayKind.passphrase => Icons.key_rounded,
    UnlockWayKind.sentence => Icons.notes_rounded,
    UnlockWayKind.random => Icons.shuffle_rounded,
    UnlockWayKind.buddy => Icons.handshake_outlined,
    UnlockWayKind.biometric => Icons.fingerprint,
  };
}

/// One way through. Every selected chip on the card has to pass.
class UnlockWayCard extends StatelessWidget {
  const UnlockWayCard({
    super.key,
    required this.title,
    required this.chips,
    this.body,
    this.onRemove,
  });

  final String title;
  final List<UnlockWayChipSpec> chips;
  final Widget? body;
  final VoidCallback? onRemove;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final remove = onRemove;
    final fields = body;
    final selectedChips = chips.where((c) => c.selected).toList();
    final selectedCount = selectedChips.length;
    final String helperText = switch (selectedCount) {
      0 => 'Pick one or more steps below',
      1 => 'Single step required',
      _ => 'AND — All $selectedCount selected steps must be completed together',
    };
    return LockinCard(
      padding: const EdgeInsets.fromLTRB(16, 14, 16, 16),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Row(
            children: [
              Expanded(child: Text(title, style: LockinType.title(palette))),
              if (remove != null)
                TextButton(onPressed: remove, child: const Text('Remove')),
            ],
          ),
          const SizedBox(height: 4),
          Text(
            helperText,
            style: LockinType.small(palette).copyWith(color: palette.muted),
          ),
          if (selectedCount >= 2) ...[
            const SizedBox(height: 6),
            Wrap(
              spacing: 4,
              runSpacing: 4,
              children: [
                for (var i = 0; i < selectedChips.length; i++) ...[
                  if (i > 0)
                    Padding(
                      padding: const EdgeInsets.symmetric(
                        horizontal: 2,
                        vertical: 4,
                      ),
                      child: Text(
                        '+',
                        style: TextStyle(
                          color: palette.muted,
                          fontWeight: FontWeight.bold,
                        ),
                      ),
                    ),
                  Container(
                    padding: const EdgeInsets.symmetric(
                      horizontal: 8,
                      vertical: 2,
                    ),
                    decoration: BoxDecoration(
                      color: palette.faint.withValues(alpha: 0.1),
                      borderRadius: BorderRadius.circular(4),
                    ),
                    child: Text(
                      unlockWayLabel(selectedChips[i].kind),
                      style: LockinType.small(palette)
                          .copyWith(fontWeight: FontWeight.w500),
                    ),
                  ),
                ],
              ],
            ),
          ],
          const SizedBox(height: 8),
          Wrap(
            spacing: 8,
            runSpacing: 8,
            children: [
              for (final chip in chips)
                LockinChip(
                  label: unlockWayLabel(chip.kind),
                  icon: unlockWayIcon(chip.kind),
                  selected: chip.selected,
                  onTap: chip.onTap,
                ),
            ],
          ),
          if (fields != null) ...[const SizedBox(height: 12), fields],
        ],
      ),
    );
  }
}
