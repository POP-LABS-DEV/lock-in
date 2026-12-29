import 'dart:async';

import 'package:flutter/material.dart';
import 'package:lockin_proto/lockin_proto.dart';

import '../../../colors.dart';
import '../../../lockin_button.dart';
import '../../../lockin_chip.dart';
import '../../../lockin_switch.dart';
import '../../../lockin_text_field.dart';
import '../../../section_label.dart';
import '../../../type.dart';
import '../pack_field.dart';
import '../rule_editor_screen.dart';
import '../rule_target.dart';
import '../target_icon.dart';
import 'editor_card.dart';
import 'option_tile.dart';
import 'rule_editor_controller.dart';
import 'social_app_card.dart';

/// Apps, pack selectors, and screen content toggle card.
class AppsSitesCard extends StatelessWidget {
  const AppsSitesCard({
    super.key,
    required this.controller,
    required this.screen,
  });

  final RuleEditorController controller;
  final RuleEditorScreen screen;

  double _gapBefore(List<Widget> items, int index) {
    if (items[index] is SectionLabel) return 24;
    if (items[index - 1] is SectionLabel) return 10;
    return 12;
  }

  /// Direct `LockinList` items preserving exact lazy scroll & gap behavior.
  static List<Widget> buildItems(
    BuildContext context, {
    required RuleEditorController controller,
    required RuleEditorScreen screen,
  }) {
    return AppsSitesCard(
      controller: controller,
      screen: screen,
    )._items(context);
  }

  @override
  Widget build(BuildContext context) {
    final items = _items(context);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        for (var i = 0; i < items.length; i++) ...[
          if (i > 0) SizedBox(height: _gapBefore(items, i)),
          items[i],
        ],
      ],
    );
  }

  List<Widget> _items(BuildContext context) {
    final palette = LockinPalette.of(context);
    final siteFields = screen.packFields
        .where((field) => field.kind == 'list')
        .toList();
    final platformFields = screen.packFields
        .where((field) => field.kind != 'list')
        .toList();
    final socialIds = {for (final p in screen.socialPacks) p.extensionId};
    final regularTargets = [
      for (final target in controller.targets)
        if (!socialIds.contains(target.extensionId)) target,
    ];
    final targetCount = regularTargets.length;
    final trailing = controller.everythingMode
        ? (controller.appExclusions.isEmpty
              ? 'Every app'
              : 'Every app, ${controller.appExclusions.length} left out')
        : targetCount == 0
        ? 'None'
        : (targetCount == 1
              ? controller.targetLabel(regularTargets.first)
              : '$targetCount targets');

    return <Widget>[
      EditorCard(
        title: 'Apps and sites',
        trailing: trailing,
        headerAction: controller.everythingMode
            ? null
            : _AddTargetPill(
                palette: palette,
                onTap: () => unawaited(controller.addApps()),
              ),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            OptionTile(
              name: 'Every app',
              subtitle: 'Applies to every app except the ones you leave out. Lock-In and Settings stay open.',
              value: controller.everythingMode,
              onChanged: (value) => controller.update(() {
                controller.everythingMode = value;
                if (value) {
                  controller.domainAllowlistMode = false;
                  controller.keywordScanScope =
                      KeywordScanScope.KEYWORD_SCAN_SCOPE_ALL_EXCEPT_EXEMPT;
                }
              }),
            ),
            if (controller.everythingMode) ...[
              const SizedBox(height: 10),
              Text(
                'Left out',
                style: LockinType.title(palette).copyWith(fontSize: 15.5),
              ),
              const SizedBox(height: 4),
              Text(
                controller.appExclusions.isEmpty
                    ? 'No apps left out.'
                    : 'These apps stay open.',
                style: LockinType.small(palette),
              ),
              if (controller.appExclusions.isNotEmpty) ...[
                const SizedBox(height: 8),
                Wrap(
                  spacing: 8,
                  runSpacing: 8,
                  children: [
                    for (final app in controller.appExclusions)
                      LockinChip(
                        label: app.name,
                        dense: true,
                        onRemove: () => controller.update(
                          () => controller.appExclusions.remove(app),
                        ),
                      ),
                  ],
                ),
              ],
              const SizedBox(height: 8),
              LockinButton(
                label: controller.appExclusions.isEmpty
                    ? 'Leave an app out'
                    : 'Change',
                kind: LockinButtonKind.secondary,
                icon: Icons.remove_circle_outline,
                onPressed: () => unawaited(controller.leaveAppsOut()),
              ),
            ] else
              _dividedContainer(
                palette: palette,
                children: regularTargets.isEmpty
                    ? [
                        RuleTargetTile(
                          title: 'Apps & domains',
                          subtitle: 'Choose what to include in this rule',
                          framed: false,
                          icon: Container(
                            width: 32,
                            height: 32,
                            decoration: BoxDecoration(
                              color: palette.tint(palette.accent, 0.14),
                              borderRadius: BorderRadius.circular(8),
                            ),
                            alignment: Alignment.center,
                            child: Icon(
                              Icons.apps_rounded,
                              color: palette.accent,
                              size: 18,
                            ),
                          ),
                          trailing: Icon(
                            Icons.chevron_right_rounded,
                            size: 18,
                            color: palette.faint,
                          ),
                          onTap: () => unawaited(controller.addApps()),
                        ),
                      ]
                    : [
                        for (final target in regularTargets)
                          _appTargetTile(target),
                      ],
                dividerIndent: 53,
              ),
            if (!controller.showDomainOptions &&
                controller.mode == EditorMode.basic) ...[
              const SizedBox(height: 8),
              LockinChip(
                key: const Key('open-domain-options'),
                label: 'Domain exceptions',
                icon: Icons.language_outlined,
                dense: true,
                onTap: () => controller.update(
                  () => controller.showDomainOptions = true,
                ),
              ),
            ],
          ],
        ),
      ),
      for (final pack in screen.socialPacks)
        SocialAppCard(pack: pack, controller: controller, screen: screen),
      if (siteFields.isNotEmpty) _packSection(context, 'Websites', siteFields),
      if (platformFields.isNotEmpty)
        _packSection(context, 'Apps and platforms', platformFields),
      if (screen.visionPrecision != null) _screenContentCard(palette),
    ];
  }

  Widget _dividedContainer({
    required LockinPalette palette,
    required List<Widget> children,
    double dividerIndent = 11,
  }) {
    return Container(
      decoration: BoxDecoration(
        color: palette.surfaceHigh.withValues(alpha: 0.42),
        borderRadius: BorderRadius.circular(LockinRadius.control),
        border: Border.all(color: palette.line),
      ),
      clipBehavior: Clip.antiAlias,
      child: Column(
        children: [
          for (var i = 0; i < children.length; i++) ...[
            if (i > 0)
              Divider(color: palette.line, height: 1, indent: dividerIndent),
            children[i],
          ],
        ],
      ),
    );
  }

  Widget _screenContentCard(LockinPalette palette) {
    final categories = screen.viceCategories;
    final activeCount = controller.visionCategories.length;
    return EditorCard(
      title: 'Screen content',
      trailing: controller.screenWatch ? '$activeCount active' : 'Off',
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          OptionTile(
            name: 'Screen content checks',
            subtitle: 'Detect distracting content while an app is open',
            value: controller.screenWatch,
            onChanged: (value) =>
                controller.update(() => controller.screenWatch = value),
          ),
          if (controller.screenWatch && categories.isNotEmpty) ...[
            Divider(color: palette.line, height: 1),
            for (final cat in categories)
              OptionTile(
                name: cat.displayName,
                subtitle: cat.description,
                value: controller.visionCategories.contains(cat.id),
                onChanged: (value) => controller.update(() {
                  if (value) {
                    controller.visionCategories.add(cat.id);
                  } else {
                    controller.visionCategories.remove(cat.id);
                  }
                }),
              ),
          ],
        ],
      ),
    );
  }

  Widget _appTargetTile(RuleTarget target) {
    return RuleTargetTile(
      title: target.name,
      subtitle: target.package.isEmpty ? null : target.package,
      framed: false,
      icon: TargetIcon(
        name: target.name,
        image: target.image,
        icon: target.icon,
        size: 32,
        selected: true,
      ),
      selected: true,
      onRemove: () =>
          controller.update(() => controller.targets.remove(target)),
    );
  }

  Widget _packChoiceTile(PackField field, ({String key, String label}) choice) {
    final selected = controller.packKey[field.id] == choice.key;
    void toggle() => controller.update(() {
      controller.packKey[field.id] = selected ? '' : choice.key;
    });
    return RuleTargetTile(
      title: choice.label,
      subtitle: field.choices.length > 1 ? field.title : null,
      framed: false,
      selected: selected,
      trailing: LockinSwitch(value: selected, onChanged: (_) => toggle()),
      onTap: toggle,
    );
  }

  Widget _packFieldBody(LockinPalette palette, PackField field) {
    if (field.choices.isEmpty) {
      return LockinTextField(
        hint: field.placeholder,
        controller: controller.packText[field.id],
        minLines: 1,
        onChanged: (_) => controller.notifyChanged(),
      );
    }
    return _dividedContainer(
      palette: palette,
      children: [
        for (final choice in field.choices) _packChoiceTile(field, choice),
      ],
    );
  }

  Widget _packSection(
    BuildContext context,
    String title,
    List<PackField> fields,
  ) {
    final palette = LockinPalette.of(context);
    final activeCount = fields
        .where((f) => controller.savedKey(f).isNotEmpty)
        .length;
    return EditorCard(
      title: title,
      trailing: activeCount == 0
          ? '${fields.length} source${fields.length == 1 ? '' : 's'}'
          : '$activeCount / ${fields.length}',
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          for (var i = 0; i < fields.length; i++) ...[
            if (i > 0) const SizedBox(height: 8),
            if (fields[i].choices.length > 1 ||
                (fields[i].choices.isEmpty && fields.length > 1)) ...[
              Text(
                fields[i].title,
                style: LockinType.small(palette)
                    .copyWith(fontWeight: FontWeight.w700),
              ),
              const SizedBox(height: 6),
            ],
            _packFieldBody(palette, fields[i]),
          ],
        ],
      ),
    );
  }
}

class _AddTargetPill extends StatelessWidget {
  const _AddTargetPill({required this.palette, required this.onTap});

  final LockinPalette palette;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    return Tooltip(
      message: 'Add target',
      child: Material(
        color: palette.tint(palette.accent, 0.14),
        borderRadius: BorderRadius.circular(LockinRadius.pill),
        clipBehavior: Clip.antiAlias,
        child: InkWell(
          onTap: onTap,
          child: Padding(
            padding: const EdgeInsets.symmetric(horizontal: 9, vertical: 4),
            child: Row(
              mainAxisSize: MainAxisSize.min,
              children: [
                Icon(Icons.add_rounded, size: 14, color: palette.accent),
                const SizedBox(width: 3),
                Text(
                  'Add',
                  style: LockinType.small(palette).copyWith(
                    fontSize: 12,
                    fontWeight: FontWeight.w700,
                    color: palette.accent,
                  ),
                ),
              ],
            ),
          ),
        ),
      ),
    );
  }
}
