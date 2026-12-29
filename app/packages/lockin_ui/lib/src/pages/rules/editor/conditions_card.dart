import 'package:flutter/material.dart';

import '../context_conditions_section.dart';
import '../calendar_section.dart';
import '../driving_section.dart';
import '../health_connect_section.dart';
import '../wearable_section.dart';
import '../lychnikon_section.dart';
import '../rule_editor_screen.dart';
import '../rule_signal.dart';
import 'editor_card.dart';
import 'rule_editor_controller.dart';

/// Lychnikon, context (location/network/bluetooth), and extension signal cards.
class ConditionsCard extends StatelessWidget {
  const ConditionsCard({
    super.key,
    required this.controller,
    required this.screen,
  });

  final RuleEditorController controller;
  final RuleEditorScreen screen;

  /// Direct `LockinList` items preserving exact lazy scroll & gap behavior.
  static List<Widget> buildItems({
    required RuleEditorController controller,
    required RuleEditorScreen screen,
  }) {
    return ConditionsCard(controller: controller, screen: screen)._items();
  }

  @override
  Widget build(BuildContext context) {
    final items = _items();
    if (items.isEmpty) return const SizedBox.shrink();
    if (items.length == 1) return items.single;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        for (var i = 0; i < items.length; i++) ...[
          if (i > 0) const SizedBox(height: 12),
          items[i],
        ],
      ],
    );
  }

  List<Widget> _items() {
    final showLychnikon =
        screen.signalChoices.any(
          (choice) => choice.extensionId == lychnikonExtensionId,
        ) ||
        controller.lychnikonRoutines.isNotEmpty;
    final showHealth =
        screen.signalChoices.any(
          (choice) => choice.extensionId == healthConnectExtensionId,
        ) ||
        controller.healthCalorieChecks.isNotEmpty ||
        controller.healthMaxDaysSinceWorkout != null;
    final showWearable =
        screen.signalChoices.any(
          (choice) => choice.extensionId == wearableExtensionId,
        ) ||
        controller.wearableMinBpm != null;
    final showDriving =
        screen.signalChoices.any(
          (choice) => choice.extensionId == drivingExtensionId,
        ) ||
        controller.drivingWarnHoldS != null ||
        controller.drivingPunishHoldS != null;
    final showCalendar =
        screen.signalChoices.any(
          (choice) => choice.extensionId == calendarExtensionId,
        ) ||
        controller.calendarGapMinutes != null ||
        controller.calendarUnloggedMinutes != null ||
        controller.calendarFailClosed;
    const companionIds = {
      lychnikonExtensionId,
      healthConnectExtensionId,
      drivingExtensionId,
      calendarExtensionId,
    };
    final activeSignalKeys = {
      for (final clause in controller.signals)
        '${clause.extensionId}\n${clause.signalId}',
    };
    const wearableRolled = {'hr_max_15m', 'hr_max_60m'};
    final signalChoices = [
      for (final choice in screen.signalChoices)
        if ((!companionIds.contains(choice.extensionId) ||
                activeSignalKeys.contains(
                  '${choice.extensionId}\n${choice.id}',
                )) &&
            !(choice.extensionId == wearableExtensionId &&
                wearableRolled.contains(choice.id) &&
                !activeSignalKeys.contains(
                  '${choice.extensionId}\n${choice.id}',
                )))
          choice,
    ];
    final showContext =
        screen.onManagePlaces != null ||
        screen.onPickNetwork != null ||
        screen.onPickBluetooth != null ||
        screen.contextPlaces.isNotEmpty ||
        screen.contextNetworks.isNotEmpty ||
        screen.contextBluetooth.isNotEmpty ||
        controller.locationPlaceIds.isNotEmpty ||
        controller.networkIds.isNotEmpty ||
        controller.networkIncludeUnknownWifi ||
        controller.networkIncludeOffline ||
        controller.bluetoothDeviceIds.isNotEmpty;
    final showSignals =
        signalChoices.isNotEmpty || controller.signals.isNotEmpty;

    return <Widget>[
      if (showLychnikon)
        LychnikonSection(
          routines: controller.lychnikonRoutines,
          penaltyEnabled: controller.lychnikonPenaltyEnabled,
          penaltyDays: controller.lychnikonPenaltyDays,
          failClosed: controller.lychnikonFailClosed,
          editable: screen.whenEditable && screen.signalsStructural,
          collapsible: true,
          onRoutinesChanged: (next) =>
              controller.update(() => controller.lychnikonRoutines = next),
          onPenaltyEnabledChanged: (value) => controller.update(
            () => controller.lychnikonPenaltyEnabled = value,
          ),
          onPenaltyDaysChanged: (value) =>
              controller.update(() => controller.lychnikonPenaltyDays = value),
          onFailClosedChanged: (value) =>
              controller.update(() => controller.lychnikonFailClosed = value),
        ),
      if (showHealth)
        HealthConnectSection(
          checks: controller.healthCalorieChecks,
          maxDaysSinceWorkout: controller.healthMaxDaysSinceWorkout,
          failClosed: controller.healthFailClosed,
          editable: screen.whenEditable && screen.signalsStructural,
          collapsible: true,
          onRequestAccess: screen.onRequestHealthAccess,
          onChecksChanged: (next) =>
              controller.update(() => controller.healthCalorieChecks = next),
          onMaxDaysChanged: (value) => controller.update(
            () => controller.healthMaxDaysSinceWorkout = value,
          ),
          onFailClosedChanged: (value) =>
              controller.update(() => controller.healthFailClosed = value),
        ),
      if (showWearable)
        WearableSection(
          windowMinutes: controller.wearableWindowMinutes,
          minBpm: controller.wearableMinBpm,
          failClosed: controller.wearableFailClosed,
          editable: screen.whenEditable && screen.signalsStructural,
          collapsible: true,
          onWindowMinutesChanged: (value) =>
              controller.update(() => controller.wearableWindowMinutes = value),
          onMinBpmChanged: (value) =>
              controller.update(() => controller.wearableMinBpm = value),
          onFailClosedChanged: (value) =>
              controller.update(() => controller.wearableFailClosed = value),
        ),
      if (showDriving)
        DrivingSection(
          warnHoldS: controller.drivingWarnHoldS,
          punishHoldS: controller.drivingPunishHoldS,
          useCap: controller.drivingUseCap,
          useLimit: controller.drivingUseLimit,
          failClosed: controller.drivingFailClosed,
          editable: screen.whenEditable && screen.signalsStructural,
          collapsible: true,
          onWarnHoldChanged: (value) =>
              controller.update(() => controller.drivingWarnHoldS = value),
          onPunishHoldChanged: (value) =>
              controller.update(() => controller.drivingPunishHoldS = value),
          onUseCapChanged: (value) =>
              controller.update(() => controller.drivingUseCap = value),
          onUseLimitChanged: (value) =>
              controller.update(() => controller.drivingUseLimit = value),
          onFailClosedChanged: (value) =>
              controller.update(() => controller.drivingFailClosed = value),
        ),
      if (showCalendar)
        CalendarSection(
          gapMinutes: controller.calendarGapMinutes,
          unloggedMinutes: controller.calendarUnloggedMinutes,
          failClosed: controller.calendarFailClosed,
          editable: screen.whenEditable && screen.signalsStructural,
          collapsible: true,
          onOpenSettings: screen.onOpenCalendar,
          onGapMinutesChanged: (value) =>
              controller.update(() => controller.calendarGapMinutes = value),
          onUnloggedMinutesChanged: (value) => controller.update(
            () => controller.calendarUnloggedMinutes = value,
          ),
          onFailClosedChanged: (value) =>
              controller.update(() => controller.calendarFailClosed = value),
        ),
      if (showContext)
        ContextConditionsSection(
          places: screen.contextPlaces,
          selectedPlaceIds: controller.locationPlaceIds,
          locationMode: controller.locationMode,
          locationDwellMinutes: controller.locationDwellMinutes,
          locationFailClosed: controller.locationFailClosed,
          onPlaceIdsChanged: (next) =>
              controller.update(() => controller.locationPlaceIds = next),
          onLocationModeChanged: (mode) => controller.update(() {
            controller.locationMode = mode;
            if (controller.locationPlaceIds.isEmpty &&
                screen.contextPlaces.length == 1) {
              controller.locationPlaceIds = {screen.contextPlaces.single.id};
            }
          }),
          onLocationDwellMinutesChanged: (m) =>
              controller.update(() => controller.locationDwellMinutes = m),
          onLocationFailClosedChanged: (v) =>
              controller.update(() => controller.locationFailClosed = v),
          onManagePlaces: screen.onManagePlaces,
          networks: screen.contextNetworks,
          selectedNetworkIds: controller.networkIds,
          networkIncludeUnknownWifi: controller.networkIncludeUnknownWifi,
          networkIncludeOffline: controller.networkIncludeOffline,
          networkMode: controller.networkMode,
          networkFailClosed: controller.networkFailClosed,
          onNetworkIdsChanged: (next) =>
              controller.update(() => controller.networkIds = next),
          onNetworkUnknownWifiChanged: (v) =>
              controller.update(() => controller.networkIncludeUnknownWifi = v),
          onNetworkOfflineChanged: (v) =>
              controller.update(() => controller.networkIncludeOffline = v),
          onNetworkModeChanged: (m) =>
              controller.update(() => controller.networkMode = m),
          onNetworkFailClosedChanged: (v) =>
              controller.update(() => controller.networkFailClosed = v),
          onAddNetwork: screen.onPickNetwork,
          bluetoothDevices: screen.contextBluetooth,
          selectedBluetoothIds: controller.bluetoothDeviceIds,
          bluetoothMode: controller.bluetoothMode,
          bluetoothFailClosed: controller.bluetoothFailClosed,
          onBluetoothIdsChanged: (next) =>
              controller.update(() => controller.bluetoothDeviceIds = next),
          onBluetoothModeChanged: (m) =>
              controller.update(() => controller.bluetoothMode = m),
          onBluetoothFailClosedChanged: (v) =>
              controller.update(() => controller.bluetoothFailClosed = v),
          onAddBluetooth: screen.onPickBluetooth,
          editable: screen.whenEditable && screen.signalsStructural,
        ),
      if (showSignals)
        EditorCard(
          title: 'Signals',
          trailing: controller.signals.isEmpty
              ? 'Off'
              : '${controller.signals.length} active',
          collapsible: true,
          initiallyExpanded: controller.signals.isNotEmpty,
          child: RuleSignalSection(
            choices: signalChoices,
            clauses: controller.signals,
            structural: screen.signalsStructural,
            locked: screen.lockedSignals,
            onChanged: (next) =>
                controller.update(() => controller.signals = next),
          ),
        ),
    ];
  }
}
