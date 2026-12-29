import 'package:flutter/material.dart';

import 'colors.dart';
import 'lockin_chip.dart';
import 'lockin_scaffold.dart';
import 'type.dart';

enum HeldInstallKind { waiting, classify }

const heldCategories = <String>[
  'browser',
  'gambling',
  'social',
  'dating',
  'nsfw',
  'games',
  'entertainment',
  'shopping',
  'news',
  'food',
  'productivity',
  'communication',
  'finance',
  'education',
  'health',
  'creativity',
  'travel',
  'tools',
  'other',
];

const heldCategoryLabels = <String, String>{
  'browser': 'Browser',
  'gambling': 'Gambling',
  'social': 'Social',
  'dating': 'Dating',
  'nsfw': 'NSFW',
  'games': 'Games',
  'entertainment': 'Entertainment',
  'shopping': 'Shopping',
  'news': 'News',
  'food': 'Food',
  'productivity': 'Productivity',
  'communication': 'Communication',
  'finance': 'Finance',
  'education': 'Education',
  'health': 'Health',
  'creativity': 'Creativity',
  'travel': 'Travel',
  'tools': 'Tools',
  'other': 'Other',
};

/// A new install while it is looked up, then the category pick. A category does not lock the app.
class HeldInstallScreen extends StatelessWidget {
  const HeldInstallScreen({
    super.key,
    required this.label,
    required this.kind,
    this.category,
    this.onCategory,
    this.note = '',
    this.extra,
    this.onBack,
  });

  final String label;
  final HeldInstallKind kind;
  final String? category;
  final ValueChanged<String>? onCategory;
  final String note;
  final Widget? extra;
  final VoidCallback? onBack;

  @override
  Widget build(BuildContext context) {
    final name = label.trim().isEmpty ? 'This app' : label.trim();
    final line = switch (kind) {
      HeldInstallKind.waiting => '$name stays blocked while it is looked up.',
      HeldInstallKind.classify =>
        'Pass the barrier, then pick one category for $name.',
    };
    final palette = LockinPalette.of(context);
    return LockinScaffold(
      title: switch (kind) {
        HeldInstallKind.waiting => 'New app',
        HeldInstallKind.classify => 'Classify',
      },
      onBack: onBack,
      body: ListView(
        padding: const EdgeInsets.fromLTRB(20, 8, 20, 24),
        children: [
          Text(line, style: LockinType.body(palette)),
          if (kind == HeldInstallKind.classify) ...[
            const SizedBox(height: 16),
            Wrap(
              spacing: 8,
              runSpacing: 8,
              children: [
                for (final id in heldCategories)
                  LockinChip(
                    label: heldCategoryLabels[id] ?? id,
                    selected: category == id,
                    onTap: onCategory == null ? null : () => onCategory!(id),
                  ),
              ],
            ),
          ],
          if (note.isNotEmpty) ...[
            const SizedBox(height: 16),
            Text(note, style: LockinType.body(palette)),
          ],
          if (extra != null) ...[const SizedBox(height: 16), extra!],
        ],
      ),
    );
  }
}
