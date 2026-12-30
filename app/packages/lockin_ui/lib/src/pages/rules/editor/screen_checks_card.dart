import 'dart:async';

import 'package:flutter/material.dart';

import '../../../adult_screen_weights.dart';
import '../../../colors.dart';
import '../../../lockin_button.dart';
import '../../../lockin_chip.dart';
import '../../../lockin_text_field.dart';
import '../../../notice_banner.dart';
import '../../../section_label.dart';
import '../../../type.dart';
import '../../../value_picker.dart';
import '../rule_draft.dart';
import '../rule_editor_screen.dart';
import '../rule_target.dart';
import 'editor_card.dart';
import 'rule_editor_controller.dart';

/// Detailed vision sampling, cutoffs, and app filter card.
class ScreenChecksCard extends StatelessWidget {
  const ScreenChecksCard({
    super.key,
    required this.controller,
    required this.screen,
  });

  final RuleEditorController controller;
  final RuleEditorScreen screen;

  @override
  Widget build(BuildContext context) {
    final weights = AdultScreenWeights.fromWire(screen.visionPrecision);
    if (weights == null || !controller.screenWatch) {
      return const SizedBox.shrink();
    }
    final palette = LockinPalette.of(context);
    final refusal = controller.intervalRefusal;
    final hasAdult = controller.visionCategories.contains('adult');
    final hasNonAdult = controller.visionCategories.any((id) => id != 'adult');

    return EditorCard(
      title: 'Screen checks',
      trailing: '${controller.sampleSeconds}s',
      collapsible: true,
      initiallyExpanded: controller.screenWatch,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          if (refusal != null) ...[
            NoticeBanner(message: refusal, tone: NoticeTone.warning),
            const SizedBox(height: 10),
          ],
          ValuePicker<int>(
            values: const [5, 10, 15, 30, 60],
            selected: controller.sampleSeconds,
            label: (value) => '$value s',
            onChanged: (value) =>
                controller.update(() => controller.sampleSeconds = value),
          ),
          const SizedBox(height: 6),
          Text(
            'Checks active screens or playing video this often (all apps if none picked).',
            style: LockinType.small(palette),
          ),
          if (hasAdult) ..._adultCutoffFields(palette),
          if (hasNonAdult) ..._viceCutoffField(palette),
          const SizedBox(height: 12),
          const SectionLabel(text: 'Inclusion filter (whitelist)'),
          const SizedBox(height: 6),
          _VisionAppFilterField(
            hint: 'e.g. com.example.app, com.other.app',
            helper: 'Apps to monitor with vision. Leave empty to monitor all apps matched by this rule.',
            textController: controller.whitelistTextController,
            controller: controller,
            onAddApp: screen.onAddApp,
          ),
          const SizedBox(height: 12),
          const SectionLabel(text: 'Exclusion filter (blacklist)'),
          const SizedBox(height: 6),
          _VisionAppFilterField(
            hint: 'e.g. com.bank.app, com.work.app',
            helper: 'Apps to bypass from vision checks, even if matched by this rule.',
            textController: controller.blacklistTextController,
            controller: controller,
            onAddApp: screen.onAddApp,
          ),
          if (hasAdult) ...[
            const SizedBox(height: 10),
            Text(
              'Confirmation weights · ${weights.label}',
              style: LockinType.small(palette),
            ),
          ],
        ],
      ),
    );
  }

  List<Widget> _adultCutoffFields(LockinPalette palette) {
    final adultCutoff = catalogAdultCutoff(screen.viceCategories);
    if (screen.viceCategories.isEmpty) {
      return [
        const SizedBox(height: 12),
        const SectionLabel(text: 'Falcons'),
        const SizedBox(height: 6),
        IgnorePointer(
          child: LockinTextField(
            hint: 'Load a bundle to see category cutoffs',
            controller: controller.falconsController,
            minLines: 1,
            onChanged: (_) => controller.notifyChanged(),
          ),
        ),
        const SizedBox(height: 10),
        const SectionLabel(text: 'Five-class'),
        const SizedBox(height: 6),
        IgnorePointer(
          child: LockinTextField(
            hint: 'Load a bundle to see category cutoffs',
            controller: controller.fiveController,
            minLines: 1,
            onChanged: (_) => controller.notifyChanged(),
          ),
        ),
      ];
    }
    if (adultCutoff == null) return const [];
    return [
      const SizedBox(height: 12),
      const SectionLabel(text: 'Falcons'),
      const SizedBox(height: 6),
      LockinTextField(
        hint: adultLineText(adultCutoff),
        controller: controller.falconsController,
        minLines: 1,
        onChanged: (_) => controller.notifyChanged(),
      ),
      const SizedBox(height: 10),
      const SectionLabel(text: 'Five-class'),
      const SizedBox(height: 6),
      LockinTextField(
        hint: 'Not set in catalog',
        controller: controller.fiveController,
        minLines: 1,
        onChanged: (_) => controller.notifyChanged(),
      ),
      const SizedBox(height: 6),
      Text(
        'Falcons hides at this line or above. Five-class hides above its line.',
        style: LockinType.small(palette),
      ),
    ];
  }

  List<Widget> _viceCutoffField(LockinPalette palette) {
    final viceCutoff = catalogViceCutoff(screen.viceCategories);
    final disabled = screen.viceCategories.isEmpty || viceCutoff == null;
    final field = LockinTextField(
      hint: screen.viceCategories.isEmpty
          ? 'Load a bundle to see category cutoffs'
          : (viceCutoff == null
                ? 'Not set in catalog'
                : adultLineText(viceCutoff)),
      controller: controller.viceCutoffController,
      minLines: 1,
      onChanged: (_) => controller.notifyChanged(),
    );
    return [
      const SizedBox(height: 12),
      const NoticeBanner(
        tone: NoticeTone.warning,
        message:
            'WIP — Non-adult visual categories are uncalibrated and untested '
            'on real screens. They will most likely not work and can cause '
            'dangerous bugs (false lockouts or missed blocks). Do not enable '
            'unless you know what you are doing.',
      ),
      const SizedBox(height: 12),
      const SectionLabel(text: 'Vice sensitivity cutoff (WIP)'),
      const SizedBox(height: 6),
      if (disabled) IgnorePointer(child: field) else field,
      const SizedBox(height: 6),
      Text(
        'Experimental sensitivity threshold for uncalibrated non-adult visual detection.',
        style: LockinType.small(palette),
      ),
    ];
  }
}

class _VisionAppFilterField extends StatelessWidget {
  const _VisionAppFilterField({
    required this.hint,
    required this.helper,
    required this.textController,
    required this.controller,
    required this.onAddApp,
  });

  final String hint;
  final String helper;
  final TextEditingController textController;
  final RuleEditorController controller;
  final Future<List<RuleTarget>?> Function(List<RuleTarget> current)? onAddApp;

  List<String> _packages() {
    return textController.text
        .split(RegExp(r'[,;\s]+'))
        .map((s) => s.trim())
        .where((s) => s.isNotEmpty)
        .toList();
  }

  void _setPackages(List<String> packages) {
    textController.text = packages.join(', ');
    controller.notifyChanged();
  }

  Future<void> _pickApps() async {
    final picker = onAddApp;
    if (picker == null) return;
    final current = [
      for (final pkg in _packages()) RuleTarget(name: pkg, package: pkg),
    ];
    final picked = await picker(current);
    if (picked == null) return;
    _setPackages(
      picked.map((t) => t.package).where((p) => p.isNotEmpty).toList(),
    );
  }

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final packages = _packages();
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        if (onAddApp != null) ...[
          if (packages.isNotEmpty) ...[
            Wrap(
              spacing: 6,
              runSpacing: 6,
              children: [
                for (final pkg in packages)
                  LockinChip(
                    label: pkg,
                    dense: true,
                    onRemove: () =>
                        _setPackages(packages.where((p) => p != pkg).toList()),
                  ),
              ],
            ),
            const SizedBox(height: 8),
          ],
          LockinButton(
            label: packages.isEmpty ? 'Choose apps' : 'Edit apps',
            kind: LockinButtonKind.secondary,
            icon: Icons.apps_rounded,
            onPressed: () => unawaited(_pickApps()),
          ),
        ] else
          LockinTextField(
            hint: hint,
            controller: textController,
            minLines: 1,
            onChanged: (_) => controller.notifyChanged(),
          ),
        const SizedBox(height: 6),
        Text(helper, style: LockinType.small(palette)),
      ],
    );
  }
}
