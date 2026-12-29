import 'package:flutter/material.dart';

import '../../colors.dart';
import '../../lockin_button.dart';
import '../../lockin_chip.dart';
import '../../lockin_group.dart';
import '../../lockin_switch.dart';
import '../../type.dart';
import 'context_draft.dart';
import 'editor/editor_card.dart';

/// Collapsible Location, Network, and Bluetooth condition drawer for rules.
class ContextConditionsSection extends StatelessWidget {
  const ContextConditionsSection({
    super.key,
    required this.places,
    required this.selectedPlaceIds,
    required this.locationMode,
    required this.locationDwellMinutes,
    required this.locationFailClosed,
    required this.onPlaceIdsChanged,
    required this.onLocationModeChanged,
    required this.onLocationDwellMinutesChanged,
    required this.onLocationFailClosedChanged,
    this.onManagePlaces,
    required this.networks,
    required this.selectedNetworkIds,
    required this.networkIncludeUnknownWifi,
    required this.networkIncludeOffline,
    required this.networkMode,
    required this.networkFailClosed,
    required this.onNetworkIdsChanged,
    required this.onNetworkUnknownWifiChanged,
    required this.onNetworkOfflineChanged,
    required this.onNetworkModeChanged,
    required this.onNetworkFailClosedChanged,
    this.onAddNetwork,
    required this.bluetoothDevices,
    required this.selectedBluetoothIds,
    required this.bluetoothMode,
    required this.bluetoothFailClosed,
    required this.onBluetoothIdsChanged,
    required this.onBluetoothModeChanged,
    required this.onBluetoothFailClosedChanged,
    this.onAddBluetooth,
    this.showLocation = true,
    this.showNetwork = true,
    this.showBluetooth = true,
    this.editable = true,
  });

  final bool showLocation, showNetwork, showBluetooth;

  final List<ContextPlaceOption> places;
  final Set<String> selectedPlaceIds, selectedNetworkIds, selectedBluetoothIds;
  final LocationRuleMode locationMode;
  final int locationDwellMinutes;
  final bool locationFailClosed,
      networkIncludeUnknownWifi,
      networkIncludeOffline,
      networkFailClosed,
      bluetoothFailClosed,
      editable;
  final ValueChanged<Set<String>> onPlaceIdsChanged,
      onNetworkIdsChanged,
      onBluetoothIdsChanged;
  final ValueChanged<LocationRuleMode> onLocationModeChanged;
  final ValueChanged<int> onLocationDwellMinutesChanged;
  final ValueChanged<bool> onLocationFailClosedChanged,
      onNetworkUnknownWifiChanged,
      onNetworkOfflineChanged,
      onNetworkFailClosedChanged,
      onBluetoothFailClosedChanged;
  final VoidCallback? onManagePlaces, onAddNetwork, onAddBluetooth;
  final List<ContextNetworkOption> networks;
  final NetworkRuleMode networkMode;
  final ValueChanged<NetworkRuleMode> onNetworkModeChanged;
  final List<ContextBluetoothOption> bluetoothDevices;
  final BluetoothRuleMode bluetoothMode;
  final ValueChanged<BluetoothRuleMode> onBluetoothModeChanged;

  void _toggle(Set<String> cur, String id, ValueChanged<Set<String>> emit) {
    if (!editable) return;
    final next = {...cur};
    if (!next.remove(id)) next.add(id);
    emit(next);
  }

  @override
  Widget build(BuildContext context) {
    final p = LockinPalette.of(context);
    final loc = showLocation && selectedPlaceIds.isNotEmpty;
    final net =
        showNetwork &&
        (selectedNetworkIds.isNotEmpty ||
            networkIncludeUnknownWifi ||
            networkIncludeOffline);
    final bt = showBluetooth && selectedBluetoothIds.isNotEmpty;
    final visibleSections = <Widget>[
      if (showLocation) _buildLocation(p, loc),
      if (showNetwork) _buildNetwork(p, net),
      if (showBluetooth) _buildBluetooth(p, bt),
    ];
    if (visibleSections.length == 1) {
      return visibleSections.single;
    }
    final active = [
      if (loc) 'Location',
      if (net) 'Network',
      if (bt) 'Bluetooth',
    ];
    return EditorCard(
      title: 'Context',
      trailing: active.isEmpty ? 'Off' : active.join(' · '),
      collapsible: true,
      initiallyExpanded: active.isNotEmpty,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          for (var i = 0; i < visibleSections.length; i++) ...[
            if (i > 0) const SizedBox(height: 10),
            visibleSections[i],
          ],
        ],
      ),
    );
  }

  Widget _buildLocation(LockinPalette p, bool active) {
    final dwell = locationDwellMinutes.clamp(5, 180);
    final names = [
      for (final place in places)
        if (selectedPlaceIds.contains(place.id)) place.name,
    ].join(', ');
    final status = !active
        ? 'Off'
        : switch (locationMode) {
            LocationRuleMode.insideAny => 'Only at $names',
            LocationRuleMode.outsideAll => 'Away from $names',
            LocationRuleMode.dwellGoal => '$dwell min at $names',
          };
    return _ContextSubSection(
      icon: Icons.place_outlined,
      title: 'Location',
      status: status,
      active: active,
      description: 'Choose when this rule applies.',
      children: [
        if (places.isEmpty)
          Text(
            'No saved places yet. Add one on the map to use location rules.',
            style: LockinType.small(p),
          )
        else ...[
          _modeChips(
            active ? locationMode : null,
            onLocationModeChanged,
            const [
              (LocationRuleMode.insideAny, 'Only at this place'),
              (LocationRuleMode.outsideAll, 'Only away from it'),
              (LocationRuleMode.dwellGoal, 'After a daily visit'),
            ],
          ),
          const SizedBox(height: 8),
          _selectChips(
            [
              for (final pl in places)
                (pl.id, '${pl.name} (${pl.radiusMeters}m)'),
            ],
            selectedPlaceIds,
            onPlaceIdsChanged,
          ),
        ],
        if (onManagePlaces != null) ...[
          const SizedBox(height: 8),
          LockinButton(
            label: places.isEmpty ? 'Add a place' : 'Manage places',
            kind: LockinButtonKind.secondary,
            onPressed: editable ? onManagePlaces : null,
          ),
        ],
        if (active) ...[
          if (locationMode == LocationRuleMode.dwellGoal) ...[
            const SizedBox(height: 8),
            Row(
              children: [
                Expanded(
                  child: Text(
                    'Required time at place today',
                    style: LockinType.small(p),
                  ),
                ),
                Text(
                  '$dwell min',
                  style: LockinType.title(p)
                      .copyWith(fontSize: 14, color: p.accent),
                ),
              ],
            ),
            Slider(
              value: dwell.toDouble(),
              min: 5,
              max: 180,
              divisions: 35,
              label: '$dwell min',
              onChanged: editable
                  ? (v) => onLocationDwellMinutesChanged((v / 5).round() * 5)
                  : null,
            ),
          ],
          const SizedBox(height: 8),
          _switchGroup([
            (
              Icons.location_off_outlined,
              'Apply this rule if location is unavailable',
              'Used when GPS or permission is off',
              locationFailClosed,
              onLocationFailClosedChanged,
            ),
          ]),
        ],
      ],
    );
  }

  Widget _buildNetwork(LockinPalette p, bool active) => _ContextSubSection(
    icon: Icons.wifi_outlined,
    title: 'Network',
    status: active ? 'On' : 'Off',
    active: active,
    description: 'Gate on Wi-Fi networks, cellular, unknown Wi-Fi, or offline.',
    children: [
      if (networks.isNotEmpty) ...[
        _selectChips(
          [for (final n in networks) (n.id, n.name)],
          selectedNetworkIds,
          onNetworkIdsChanged,
        ),
        const SizedBox(height: 8),
      ],
      if (onAddNetwork != null) ...[
        LockinButton(
          label: 'Pick Wi-Fi or SIM',
          kind: LockinButtonKind.secondary,
          onPressed: editable ? onAddNetwork : null,
        ),
        const SizedBox(height: 8),
      ],
      _switchGroup([
        (
          Icons.wifi_find_outlined,
          'Unknown Wi-Fi networks',
          'Any Wi-Fi not in your saved or seen list',
          networkIncludeUnknownWifi,
          onNetworkUnknownWifiChanged,
        ),
        (
          Icons.signal_wifi_off_outlined,
          'Offline (no internet)',
          'Active when Wi-Fi and cellular are disconnected',
          networkIncludeOffline,
          onNetworkOfflineChanged,
        ),
      ]),
      if (active) ...[
        const SizedBox(height: 10),
        _modeChips(networkMode, onNetworkModeChanged, const [
          (NetworkRuleMode.onAny, 'On selected networks'),
          (NetworkRuleMode.notOnAny, 'Not on selected networks'),
        ]),
        const SizedBox(height: 8),
        _switchGroup([
          (
            Icons.wifi_lock_outlined,
            'Block if Wi-Fi name is unavailable',
            'Fail closed when SSID cannot be read',
            networkFailClosed,
            onNetworkFailClosedChanged,
          ),
        ]),
      ],
    ],
  );

  Widget _buildBluetooth(LockinPalette p, bool active) => _ContextSubSection(
    icon: Icons.bluetooth_outlined,
    title: 'Bluetooth',
    status: active ? '${selectedBluetoothIds.length} selected' : 'Off',
    active: active,
    description:
        'Block while connected to or disconnected from paired devices.',
    children: [
      if (bluetoothDevices.isNotEmpty) ...[
        _selectChips(
          [for (final d in bluetoothDevices) (d.id, d.name)],
          selectedBluetoothIds,
          onBluetoothIdsChanged,
        ),
        const SizedBox(height: 8),
      ],
      if (onAddBluetooth != null)
        LockinButton(
          label: 'Pick paired device',
          kind: LockinButtonKind.secondary,
          onPressed: editable ? onAddBluetooth : null,
        ),
      if (active) ...[
        const SizedBox(height: 10),
        _modeChips(bluetoothMode, onBluetoothModeChanged, const [
          (BluetoothRuleMode.connectedAny, 'Connected to any'),
          (BluetoothRuleMode.disconnectedAll, 'Disconnected from all'),
        ]),
        const SizedBox(height: 8),
        _switchGroup([
          (
            Icons.bluetooth_disabled_outlined,
            'Block when Bluetooth is off',
            'Recommended for disconnected-from-all rules',
            bluetoothFailClosed,
            onBluetoothFailClosedChanged,
          ),
        ]),
      ],
    ],
  );

  Widget _selectChips(
    List<(String, String)> items,
    Set<String> selected,
    ValueChanged<Set<String>> onChanged,
  ) => _chipWrap([
    for (final (id, label) in items)
      LockinChip(
        label: label,
        dense: true,
        selected: selected.contains(id),
        onTap: editable ? () => _toggle(selected, id, onChanged) : null,
      ),
  ]);

  Widget _modeChips<T>(
    T? selected,
    ValueChanged<T> onSelect,
    List<(T, String)> options,
  ) => _chipWrap([
    for (final (value, label) in options)
      LockinChip(
        label: label,
        dense: true,
        selected: selected == value,
        onTap: editable ? () => onSelect(value) : null,
      ),
  ]);

  Widget _chipWrap(List<Widget> children) =>
      Wrap(spacing: 6, runSpacing: 6, children: children);

  Widget _switchGroup(
    List<(IconData, String, String, bool, ValueChanged<bool>)> rows,
  ) => LockinGroup(
    children: [
      for (final (icon, title, sub, val, onChanged) in rows)
        GroupRow(
          icon: icon,
          title: title,
          subtitle: sub,
          trailing: LockinSwitch(
            value: val,
            onChanged: editable ? onChanged : null,
          ),
          onTap: editable ? () => onChanged(!val) : null,
        ),
    ],
  );
}

class _ContextSubSection extends StatelessWidget {
  const _ContextSubSection({
    required this.icon,
    required this.title,
    required this.status,
    required this.active,
    required this.description,
    required this.children,
  });

  final IconData icon;
  final String title, status, description;
  final bool active;
  final List<Widget> children;

  @override
  Widget build(BuildContext context) {
    final p = LockinPalette.of(context);
    final accent = active ? p.accent : p.muted;
    return Container(
      padding: const EdgeInsets.all(10),
      decoration: BoxDecoration(
        color: p.surfaceHigh.withValues(alpha: 0.42),
        borderRadius: BorderRadius.circular(12),
        border: Border.all(
          color: active ? p.accent.withValues(alpha: 0.35) : p.line,
        ),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Row(
            children: [
              Icon(icon, size: 15, color: accent),
              const SizedBox(width: 6),
              Expanded(
                child: Text(
                  title.toUpperCase(),
                  style: LockinType.caption(p)
                      .copyWith(color: accent, letterSpacing: 1.15),
                ),
              ),
              Text(status, style: LockinType.small(p)),
            ],
          ),
          const SizedBox(height: 4),
          Text(description, style: LockinType.small(p)),
          const SizedBox(height: 8),
          ...children,
        ],
      ),
    );
  }
}
