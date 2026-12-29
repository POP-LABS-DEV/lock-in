import 'package:flutter/material.dart';

import '../../../../colors.dart';
import 'basic_rule_model.dart';
import 'rule_flow_graph.dart';
import 'rule_flow_node.dart';

/// Mode badge shown on every rule template in the New Rule Hub.
enum RuleTemplateMode { basic, flow }

/// Starter template contributed by core Lock-In or an installed extension.
class RuleTemplate {
  const RuleTemplate({
    required this.id,
    required this.title,
    required this.subtitle,
    required this.mode,
    required this.icon,
    this.extensionId,
    this.extensionLabel,
    this.tone = LockinTone.accent,
    this.basicSeed,
    this.flowSeed,
  });

  final String id;
  final String title;
  final String subtitle;
  final RuleTemplateMode mode;
  final IconData icon;

  /// Null for core templates; set to an extension id so templates only surface
  /// when that extension is actually installed.
  final String? extensionId;
  final String? extensionLabel;
  final LockinTone tone;
  final BasicRuleModel? basicSeed;
  final RuleFlowGraph? flowSeed;

  String get modeLabel => mode == RuleTemplateMode.basic ? 'Basic' : 'Flow';
}

/// Describes one block type available in the `+ Add Block` palette.
class FlowBlockOption {
  const FlowBlockOption({
    required this.kind,
    required this.category,
    required this.title,
    required this.subtitle,
    required this.icon,
    this.extensionId,
    this.extensionLabel,
    this.defaultSummary = '',
  });

  final FlowNodeKind kind;
  final FlowNodeCategory category;
  final String title;
  final String subtitle;
  final IconData icon;
  final String? extensionId;
  final String? extensionLabel;
  final String defaultSummary;

  FlowNode instantiate(String id) {
    return FlowNode(
      id: id,
      category: category,
      kind: kind,
      title: title,
      summary: defaultSummary.isEmpty ? subtitle : defaultSummary,
      extensionId: extensionId,
      extensionLabel: extensionLabel,
      alarmConfig: kind == FlowNodeKind.ringAlarm
          ? const AlarmAudioConfig()
          : null,
    );
  }
}

/// Filters templates so only core templates and installed extensions appear.
List<RuleTemplate> filterTemplatesForExtensions(
  List<RuleTemplate> templates,
  Set<String> installedExtensionIds,
) {
  return [
    for (final template in templates)
      if (template.extensionId == null ||
          installedExtensionIds.contains(template.extensionId))
        template,
  ];
}

/// Filters block options so uninstalled extensions never clutter the picker.
List<FlowBlockOption> filterBlocksForExtensions(
  List<FlowBlockOption> options,
  Set<String> installedExtensionIds,
) {
  return [
    for (final option in options)
      if (option.extensionId == null ||
          installedExtensionIds.contains(option.extensionId))
        option,
  ];
}
