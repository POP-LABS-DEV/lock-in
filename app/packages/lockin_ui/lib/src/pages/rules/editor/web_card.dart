import 'package:flutter/material.dart';

import '../../../colors.dart';
import '../../../lockin_button.dart';
import '../../../lockin_chip.dart';
import '../../../lockin_text_field.dart';
import '../../../type.dart';
import '../rule_editor_screen.dart';
import 'editor_card.dart';
import 'option_tile.dart';
import 'rule_editor_controller.dart';

/// Domain allowlist mode and domain/path exception rules card.
class WebCard extends StatelessWidget {
  const WebCard({super.key, required this.controller, required this.screen});

  final RuleEditorController controller;
  final RuleEditorScreen screen;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final active =
        controller.domainAllowlistMode ||
        controller.domainExceptions.isNotEmpty ||
        controller.hasWebTargets() ||
        controller.showDomainOptions;
    final trailing = controller.domainAllowlistMode
        ? 'Allowlist'
        : (controller.domainExceptions.isNotEmpty
              ? '${controller.domainExceptions.length} allowed'
              : (controller.hasWebTargets()
                    ? (controller.blockAtDns ? 'DNS on' : 'Browser only')
                    : 'Off'));

    return EditorCard(
      title: 'Web & DNS',
      trailing: trailing,
      collapsible: true,
      initiallyExpanded: active,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          OptionTile(
            name: 'Also block at DNS',
            subtitle: 'Send matching hosts through the VPN name block. Off keeps browser and WebView only.',
            value: controller.blockAtDns,
            onChanged: (value) =>
                controller.update(() => controller.blockAtDns = value),
          ),
          const SizedBox(height: 10),
          OptionTile(
            name: 'Block all websites except allowed domains',
            subtitle: 'Domain allowlist mode: only allowed domains and exceptions stay reachable',
            value: controller.domainAllowlistMode,
            onChanged: (value) => controller.update(() {
              controller.domainAllowlistMode = value;
              if (value) controller.everythingMode = false;
            }),
          ),
          const SizedBox(height: 10),
          Text(
            'Allowed domain exceptions',
            style: LockinType.title(palette).copyWith(fontSize: 15.5),
          ),
          const SizedBox(height: 4),
          Text(
            'Exempt domains, subdomains, or paths (e.g. docs.google.com, reddit.com/r/rust).',
            style: LockinType.small(palette),
          ),
          if (controller.domainExceptions.isNotEmpty) ...[
            const SizedBox(height: 10),
            Wrap(
              spacing: 6,
              runSpacing: 6,
              children: [
                for (final ex in controller.domainExceptions)
                  LockinChip(
                    label: ex.name,
                    icon: Icons.language_outlined,
                    dense: true,
                    onRemove: () => controller.update(
                      () => controller.domainExceptions.remove(ex),
                    ),
                  ),
              ],
            ),
          ],
          const SizedBox(height: 10),
          Row(
            children: [
              Expanded(
                child: LockinTextField(
                  hint: 'docs.google.com or reddit.com/r/rust',
                  controller: controller.exceptionInputController,
                  minLines: 1,
                ),
              ),
              const SizedBox(width: 8),
              LockinButton(
                label: 'Add',
                kind: LockinButtonKind.secondary,
                onPressed: controller.addDomainException,
              ),
            ],
          ),
        ],
      ),
    );
  }
}
