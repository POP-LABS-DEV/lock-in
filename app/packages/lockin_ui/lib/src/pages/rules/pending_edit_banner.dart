import 'package:flutter/material.dart';

import '../../colors.dart';
import '../../lockin_button.dart';
import '../../lockin_card.dart';
import '../../lockin_pill.dart';
import '../../type.dart';

/// The protected change still waiting on this rule, with a way to complete or drop it.
class PendingEditBanner extends StatelessWidget {
  const PendingEditBanner({
    super.key,
    required this.sentence,
    required this.onDiscard,
    this.onComplete,
    this.notice,
  });

  /// What the waiting change would do. Empty uses a plain fallback.
  final String sentence;
  final VoidCallback? onDiscard;
  final VoidCallback? onComplete;

  /// Discard refusal. Null or blank leaves the card as it is today.
  final String? notice;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final line = sentence.trim();
    final fault = notice?.trim();
    return LockinCard(
      sideBar: palette.info,
      padding: const EdgeInsets.fromLTRB(16, 14, 16, 14),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          const LockinPill(
            label: 'Pending Change',
            tone: LockinTone.info,
            icon: Icons.hourglass_top_rounded,
          ),
          const SizedBox(height: 10),
          Text(
            line.isEmpty ? 'A change to this rule is waiting.' : line,
            style: LockinType.body(palette),
          ),
          if (fault != null && fault.isNotEmpty) ...[
            const SizedBox(height: 8),
            Text(
              fault,
              style: LockinType.body(palette).copyWith(color: palette.danger),
            ),
          ],
          const SizedBox(height: 12),
          Row(
            children: [
              Expanded(
                child: LockinButton(
                  label: 'Discard Change',
                  kind: LockinButtonKind.secondary,
                  onPressed: onDiscard,
                ),
              ),
              if (onComplete != null) ...[
                const SizedBox(width: 10),
                Expanded(
                  child: LockinButton(
                    label: 'Finish Edit',
                    onPressed: onComplete,
                  ),
                ),
              ],
            ],
          ),
        ],
      ),
    );
  }
}
