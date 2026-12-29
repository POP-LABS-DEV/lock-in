import 'package:flutter/material.dart';
import 'package:lockin_proto/lockin_proto.dart';

import '../../../colors.dart';
import '../../../lockin_chip.dart';
import '../../../type.dart';
import '../rule_editor_screen.dart';
import '../rule_target.dart';
import 'editor_card.dart';
import 'keyword_widgets.dart';
import 'rule_editor_controller.dart';

/// Keyword blocking section card.
class KeywordsCard extends StatelessWidget {
  const KeywordsCard({
    super.key,
    required this.controller,
    required this.screen,
  });

  final RuleEditorController controller;
  final RuleEditorScreen screen;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final keywords = controller.keywords;
    final selectedOnly =
        controller.keywordScanScope ==
        KeywordScanScope.KEYWORD_SCAN_SCOPE_SELECTED_PACKAGES_ONLY;

    return EditorCard(
      title: 'Keyword blocking',
      trailing: keywords.isEmpty
          ? 'Off'
          : '${keywords.length} term${keywords.length == 1 ? '' : 's'}',
      collapsible: true,
      initiallyExpanded: keywords.isNotEmpty,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Text(
            controller.everythingMode
                ? 'Block when these terms appear. Every app is scanned except the ones left out above.'
                : 'Block when these terms appear in on-screen accessibility text.',
            style: LockinType.small(palette),
          ),
          const SizedBox(height: 10),
          KeywordTagsInput(
            keywords: keywords,
            inputController: controller.keywordInputController,
            onAddKeyword: (keyword) => controller.update(() {
              if (!controller.keywords.contains(keyword)) {
                controller.keywords = [...controller.keywords, keyword];
              }
            }),
            onRemoveKeyword: (keyword) => controller.update(() {
              controller.keywords = controller.keywords
                  .where((k) => k != keyword)
                  .toList();
            }),
          ),
          const SizedBox(height: 12),
          Text(
            'Scan in',
            style: LockinType.title(palette).copyWith(fontSize: 15),
          ),
          const SizedBox(height: 6),
          Wrap(
            spacing: 6,
            runSpacing: 6,
            children: [
              for (final item in const [
                (
                  KeywordScanScope.KEYWORD_SCAN_SCOPE_ALL_EXCEPT_EXEMPT,
                  'All apps (except exempt)',
                ),
                (
                  KeywordScanScope.KEYWORD_SCAN_SCOPE_BROWSERS_ONLY,
                  'Browsers only',
                ),
                (
                  KeywordScanScope.KEYWORD_SCAN_SCOPE_SELECTED_PACKAGES_ONLY,
                  'Selected apps only',
                ),
              ])
                LockinChip(
                  label: item.$2,
                  dense: true,
                  selected: controller.keywordScanScope == item.$1,
                  onTap: () => controller.update(
                    () => controller.keywordScanScope = item.$1,
                  ),
                ),
            ],
          ),
          if (selectedOnly) ...[
            const SizedBox(height: 12),
            KeywordAppPicker(
              title: 'Apps to scan',
              subtitle: 'Only these apps will be checked for keywords',
              apps: controller.keywordScanApps,
              onRemoveApp: (app) => controller.update(
                () => controller.keywordScanApps.remove(app),
              ),
              onPickApps: () async {
                final result = await _pickApps(
                  context,
                  'Apps to scan for keywords',
                  controller.keywordScanApps,
                );
                if (result != null) {
                  controller.update(() => controller.keywordScanApps = result);
                }
              },
            ),
          ],
          const SizedBox(height: 12),
          KeywordAppPicker(
            title: 'Exempt apps (this rule)',
            subtitle: "Never scanned for this rule's keywords. Global exempt apps in Settings still apply.",
            apps: controller.keywordExemptApps,
            onRemoveApp: (app) => controller.update(
              () => controller.keywordExemptApps.remove(app),
            ),
            onPickApps: () async {
              final result = await _pickApps(
                context,
                'Exempt apps for this rule',
                controller.keywordExemptApps,
              );
              if (result != null) {
                controller.update(() => controller.keywordExemptApps = result);
              }
            },
          ),
        ],
      ),
    );
  }

  Future<List<String>?> _pickApps(
    BuildContext context,
    String title,
    List<String> current,
  ) async {
    final picker = screen.onAddApp;
    if (picker != null) {
      final picked = await picker([
        for (final pkg in current) RuleTarget(name: pkg, package: pkg),
      ]);
      return picked?.map((t) => t.package).where((p) => p.isNotEmpty).toList();
    }
    return pickKeywordAppsDialog(context, title, current);
  }
}
