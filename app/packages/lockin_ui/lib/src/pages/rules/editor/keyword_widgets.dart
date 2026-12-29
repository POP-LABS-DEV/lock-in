import 'package:flutter/material.dart';

import '../../../colors.dart';
import '../../../lockin_button.dart';
import '../../../lockin_chip.dart';
import '../../../lockin_text_field.dart';
import '../../../type.dart';

/// Input and chip list for on-screen keyword blocking terms.
class KeywordTagsInput extends StatelessWidget {
  const KeywordTagsInput({
    super.key,
    required this.keywords,
    required this.inputController,
    required this.onAddKeyword,
    required this.onRemoveKeyword,
  });

  final List<String> keywords;
  final TextEditingController inputController;
  final void Function(String) onAddKeyword;
  final void Function(String) onRemoveKeyword;

  void _commitKeyword() {
    final text = inputController.text.trim();
    if (text.isEmpty) return;
    onAddKeyword(text);
    inputController.clear();
  }

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        if (keywords.isNotEmpty) ...[
          Wrap(
            spacing: 8,
            runSpacing: 8,
            children: [
              for (final keyword in keywords)
                LockinChip(
                  label: keyword,
                  onRemove: () => onRemoveKeyword(keyword),
                ),
            ],
          ),
          const SizedBox(height: 10),
        ],
        Row(
          children: [
            Expanded(
              child: LockinTextField(
                hint: 'Add term (e.g. shorts, news)',
                controller: inputController,
                minLines: 1,
                onChanged: (_) {},
              ),
            ),
            const SizedBox(width: 8),
            LockinButton(
              label: 'Add',
              kind: LockinButtonKind.secondary,
              onPressed: _commitKeyword,
            ),
          ],
        ),
        const SizedBox(height: 4),
        Text(
          keywords.isEmpty
              ? 'Add terms to match against on-screen accessibility text.'
              : '${keywords.length} term${keywords.length == 1 ? '' : 's'} active',
          style: LockinType.small(palette),
        ),
      ],
    );
  }
}

/// Package list selector for keyword scan inclusion or exemption.
class KeywordAppPicker extends StatelessWidget {
  const KeywordAppPicker({
    super.key,
    required this.title,
    required this.subtitle,
    required this.apps,
    required this.onPickApps,
    this.onRemoveApp,
  });

  final String title;
  final String subtitle;
  final List<String> apps;
  final Future<void> Function() onPickApps;
  final void Function(String)? onRemoveApp;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Text(title, style: LockinType.title(palette).copyWith(fontSize: 15.5)),
        const SizedBox(height: 2),
        Text(subtitle, style: LockinType.small(palette)),
        const SizedBox(height: 8),
        if (apps.isEmpty)
          Text('No apps selected', style: LockinType.small(palette))
        else ...[
          Wrap(
            spacing: 8,
            runSpacing: 8,
            children: [
              for (final app in apps)
                LockinChip(
                  label: app,
                  onRemove: onRemoveApp != null
                      ? () => onRemoveApp!(app)
                      : null,
                ),
            ],
          ),
          const SizedBox(height: 8),
        ],
        LockinButton(
          label: apps.isEmpty ? 'Choose apps' : 'Add more apps',
          kind: LockinButtonKind.secondary,
          icon: Icons.add,
          onPressed: onPickApps,
        ),
      ],
    );
  }
}

/// Dialog fallback for editing comma-separated package names when no app picker
/// callback is supplied.
Future<List<String>?> pickKeywordAppsDialog(
  BuildContext context,
  String title,
  List<String> current,
) async {
  final textController = TextEditingController(text: current.join(', '));
  final result = await showDialog<List<String>>(
    context: context,
    builder: (context) => AlertDialog(
      title: Text(title),
      content: TextField(
        controller: textController,
        decoration: const InputDecoration(
          hintText: 'com.example.app, com.other.app',
          labelText: 'Package names (comma-separated)',
        ),
        maxLines: 3,
      ),
      actions: [
        TextButton(
          onPressed: () => Navigator.pop(context),
          child: const Text('Cancel'),
        ),
        TextButton(
          onPressed: () {
            final apps = textController.text
                .split(RegExp(r'[,;\s]+'))
                .map((s) => s.trim())
                .where((s) => s.isNotEmpty)
                .toList();
            Navigator.pop(context, apps);
          },
          child: const Text('Save'),
        ),
      ],
    ),
  );
  textController.dispose();
  return result;
}
