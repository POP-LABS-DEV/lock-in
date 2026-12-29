import 'package:flutter/material.dart';

import '../../../lockin_button.dart';
import '../../../lockin_chip.dart';
import '../../../lockin_text_field.dart';
import '../../../section_label.dart';
import 'rule_editor_controller.dart';

/// Legacy "Preview which app" target chip picker.
class NowTargetPicker extends StatelessWidget {
  const NowTargetPicker({super.key, required this.controller});

  final RuleEditorController controller;

  @override
  Widget build(BuildContext context) {
    final targets = controller.targets;
    if (targets.length <= 1) return const SizedBox.shrink();
    final selected = targets.any((t) => t.package == controller.nowTarget)
        ? controller.nowTarget
        : targets.first.package;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        const SectionLabel(text: 'Preview which app'),
        Wrap(
          spacing: 8,
          runSpacing: 8,
          children: [
            for (final target in targets)
              LockinChip(
                label: target.name,
                selected: selected == target.package,
                onTap: () => controller.update(
                  () => controller.nowTarget = target.package,
                ),
              ),
          ],
        ),
      ],
    );
  }
}

/// Legacy "Use for minutes" scenario inputs.
class ScenarioUseSection extends StatelessWidget {
  const ScenarioUseSection({super.key, required this.controller});

  final RuleEditorController controller;

  @override
  Widget build(BuildContext context) {
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        const SectionLabel(text: 'Use for minutes'),
        LockinTextField(
          key: const Key('scenario-app'),
          hint: 'App',
          controller: controller.scenarioAppController,
          minLines: 1,
        ),
        const SizedBox(height: 8),
        LockinTextField(
          key: const Key('scenario-minutes'),
          hint: 'Minutes',
          controller: controller.scenarioMinutesController,
          minLines: 1,
        ),
        const SizedBox(height: 8),
        LockinTextField(
          key: const Key('scenario-used'),
          hint: 'Already used',
          controller: controller.scenarioUsedController,
          minLines: 1,
        ),
        const SizedBox(height: 8),
        const Text(
          'Open, a fact change, a pass, and a disconnected provider are still out.',
        ),
        const SizedBox(height: 8),
        LockinButton(
          key: const Key('scenario-run'),
          label: 'Use for minutes',
          kind: LockinButtonKind.secondary,
          onPressed: controller.useForMinutes,
        ),
      ],
    );
  }
}
