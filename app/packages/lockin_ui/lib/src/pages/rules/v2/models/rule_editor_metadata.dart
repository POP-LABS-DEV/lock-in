import 'package:flutter/material.dart';

import '../../context_draft.dart';
import '../../social_app_pack.dart';
import '../../rule_draft.dart';
import 'basic_rule_model.dart';
import 'rule_flow_node.dart';
import 'rule_template.dart';

/// Metadata for one installed extension signal exposed in the generic Signal block.
class ExtensionSignalCatalogEntry {
  const ExtensionSignalCatalogEntry({
    required this.extensionId,
    required this.extensionName,
    required this.signalId,
    required this.displayName,
    this.description = '',
    this.valueType = 'bool',
    this.keyed = false,
    this.operators = const ['eq', 'ne'],
  });

  final String extensionId;
  final String extensionName;
  final String signalId;
  final String displayName;
  final String description;

  /// `'bool'`, `'int'`, `'double'`, or `'string'`.
  final String valueType;
  final bool keyed;
  final List<String> operators;
}

/// Live extension, device, and picker metadata supplied to Rules v2 editors.
///
/// Every field has a clean empty default so gallery slides and pure widget
/// tests need zero platform setup while the live app supplies full device data.
class RuleEditorMetadata {
  const RuleEditorMetadata({
    this.profiles = const {},
    this.installedExtensionIds = const {},
    this.socialPacks = const [],
    this.visionPrecision,
    this.viceCategories = const [],
    this.contextPlaces = const [],
    this.contextNetworks = const [],
    this.contextBluetooth = const [],
    this.availableSignals = const [],
    this.devices = const [],
    this.alarmSounds = const [
      (id: 'morning_bell', name: 'Morning Bell (Default)'),
      (id: 'classic_siren', name: 'Classic Siren'),
      (id: 'chime_pulse', name: 'Chime Pulse'),
    ],
    this.protectionLocked = false,
    this.saveDisabled = false,
    this.availableConditionBlocks = const [],
    this.onPickTargets,
    this.onPickRedirectApp,
    this.onManagePlaces,
    this.onPickNetwork,
    this.onPickBluetooth,
    this.onRequestHealthAccess,
    this.onOpenCalendar,
    this.onManageAlarmSounds,
  });

  final Map<String, String> profiles;
  final Set<String> installedExtensionIds;
  final List<SocialAppPackOption> socialPacks;
  final String? visionPrecision;
  final List<ViceCategoryInfo> viceCategories;
  final List<ContextPlaceOption> contextPlaces;
  final List<ContextNetworkOption> contextNetworks;
  final List<ContextBluetoothOption> contextBluetooth;
  final List<ExtensionSignalCatalogEntry> availableSignals;
  final List<({String id, String name, String platform})> devices;
  final List<({String id, String name})> alarmSounds;
  final bool protectionLocked;
  final bool saveDisabled;
  final List<FlowBlockOption> availableConditionBlocks;

  final Future<List<BasicTargetItem>?> Function(List<BasicTargetItem> current)?
  onPickTargets;
  final Future<RedirectTarget?> Function(RedirectTarget? current)?
  onPickRedirectApp;
  final Future<void> Function()? onManagePlaces;
  final Future<void> Function()? onPickNetwork;
  final Future<void> Function()? onPickBluetooth;
  final VoidCallback? onRequestHealthAccess;
  final VoidCallback? onOpenCalendar;
  final VoidCallback? onManageAlarmSounds;

  bool hasExtension(String id) => installedExtensionIds.contains(id);

  SocialAppPackOption? socialPackFor(String? extensionId) {
    if (extensionId == null || extensionId.isEmpty) return null;
    for (final pack in socialPacks) {
      if (pack.extensionId == extensionId) return pack;
    }
    return null;
  }

  /// Pack for a social extension id or one of its app ids.
  SocialAppPackOption? packForTarget({String? extensionId, String? appId}) {
    final byExtension = socialPackFor(extensionId);
    if (byExtension != null) return byExtension;
    if (appId == null || appId.isEmpty) return null;
    for (final pack in socialPacks) {
      if (pack.appIds.contains(appId)) return pack;
    }
    return null;
  }
}
