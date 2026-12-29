import 'dart:async';

import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:lockin_enforcer/lockin_enforcer.dart'
    show isLinuxDesktop, isMacDesktop;
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

import '../data/providers.dart';
import '../device/facts.dart';
import '../device/permissions_page.dart';
import 'settings_page.dart';

const _archGeoclueHint =
    'On Arch, install GeoClue2 and start it: sudo pacman -S geoclue && sudo systemctl enable --now geoclue.service';

/// `/settings/permissions`. Linux adds the GeoClue2 location switch.
class SettingsPermissionsPage extends StatelessWidget {
  const SettingsPermissionsPage({super.key});

  @override
  Widget build(BuildContext context) {
    if (isMacDesktop) return const MacPermissionsPage();
    if (!isLinuxDesktop) return const PermissionsPage();
    // GeoClue2 and Hyprland permission copy stay on the Linux desktop.
    return const DesktopPermissionsPage();
  }
}

class DesktopPermissionsPage extends ConsumerStatefulWidget {
  const DesktopPermissionsPage({super.key});

  @override
  ConsumerState<DesktopPermissionsPage> createState() =>
      _DesktopPermissionsPageState();
}

class _DesktopPermissionsPageState
    extends ConsumerState<DesktopPermissionsPage> {
  DeviceState? _device;
  ({bool granted, bool geoclueAvailable, String detail})? _location;
  String? _fault;

  @override
  void initState() {
    super.initState();
    unawaited(_load());
  }

  Future<void> _load() async {
    String? fault;
    DeviceState? device;
    try {
      final bytes = await ref.read(deviceRepoProvider).state();
      device = decodeDevice(bytes);
    } catch (_) {
      fault = 'Could not read permissions on this computer.';
    }
    ({bool granted, bool geoclueAvailable, String detail})? location;
    try {
      location = await ref.read(deviceRepoProvider).locationStatus();
    } catch (_) {
      location = (
        granted: false,
        geoclueAvailable: false,
        detail: 'Could not read desktop location status.',
      );
    }
    if (!mounted) return;
    setState(() {
      _device = device;
      _location = location;
      _fault = fault;
    });
  }

  Future<void> _setLocation(bool granted) async {
    await ref.read(deviceRepoProvider).setLocationPermission(granted);
    if (!mounted) return;
    await _load();
  }

  Future<void> _open(int index, List<String> ids) async {
    if (index < 0 || index >= ids.length) return;
    final result = await ref
        .read(deviceRepoProvider)
        .openPermission(ids[index]);
    if (!mounted) return;
    if (!result.ok) {
      setState(() => _fault = result.reason ?? 'Could not open that setting.');
    }
    await _load();
  }

  @override
  Widget build(BuildContext context) {
    final location = _location;
    final device = _device;
    if (location == null || (device == null && _fault == null)) {
      return LockinScaffold(
        title: 'Permissions',
        onBack: () => settingsBack(context),
        body: Center(
          child: Text(
            'Reading this computer.',
            style: LockinType.body(LockinPalette.of(context)),
          ),
        ),
      );
    }
    final reported = device?.provisioning.steps ?? const <ProvisioningStep>[];
    final steps = setupViews(
      reported,
      deviceOwner: device?.provisioning.deviceOwner ?? false,
    );
    final ids = setupIds(reported);
    final owner = device?.provisioning.deviceOwner ?? false;
    final fault = _fault;
    return LockinScaffold(
      title: 'Permissions',
      onBack: () => settingsBack(context),
      body: LockinList(
        children: [
          if (fault != null)
            NoticeBanner(tone: NoticeTone.warning, message: fault),
          const SectionLabel(text: 'Location'),
          LockinGroup(
            children: [
              GroupRow(
                title: 'Location',
                subtitle: _locationSubtitle(location),
                icon: Icons.place_outlined,
                trailing: LockinSwitch(
                  value: location.granted,
                  onChanged: (value) => unawaited(_setLocation(value)),
                ),
              ),
            ],
          ),
          NoticeBanner(
            tone: location.geoclueAvailable
                ? NoticeTone.info
                : NoticeTone.warning,
            message: _locationBanner(location),
          ),
          NoticeBanner(
            message: 'You can write rules first. They will not hold until these are on.',
          ),
          for (var i = 0; i < steps.length; i++)
            StageCard(
              index: i + 1,
              title: steps[i].title,
              body: steps[i].body,
              state: steps[i].state,
              actionLabel: steps[i].actionLabel,
              onAction: () {
                if (i < ids.length && ids[i] == 'device_admin' && owner) {
                  unawaited(context.push('/settings/decommission'));
                } else {
                  unawaited(_open(i, ids));
                }
              },
            ),
        ],
      ),
    );
  }
}

String _locationSubtitle(
  ({bool granted, bool geoclueAvailable, String detail}) status,
) {
  final permission = status.granted ? 'On' : 'Off';
  if (!status.geoclueAvailable) {
    return '$permission. GeoClue2 needs to be enabled.';
  }
  return '$permission. GeoClue2 is available.';
}

/// Mac permission prompts: Accessibility, Screen Recording, tunnel, daemon.
class MacPermissionsPage extends ConsumerStatefulWidget {
  const MacPermissionsPage({super.key, this.title = 'Permissions'});

  final String title;

  @override
  ConsumerState<MacPermissionsPage> createState() => _MacPermissionsPageState();
}

class _MacPermissionsPageState extends ConsumerState<MacPermissionsPage> {
  DeviceState? _device;
  String? _fault;

  @override
  void initState() {
    super.initState();
    unawaited(_load());
  }

  Future<void> _load() async {
    try {
      final bytes = await ref.read(deviceRepoProvider).state();
      if (!mounted) return;
      setState(() {
        _device = decodeDevice(bytes);
        _fault = null;
      });
    } catch (_) {
      if (!mounted) return;
      setState(() => _fault = 'Could not read permissions on this Mac.');
    }
  }

  Future<void> _open(int index, List<String> ids) async {
    if (index < 0 || index >= ids.length) return;
    final result = await ref
        .read(deviceRepoProvider)
        .openPermission(ids[index]);
    if (!mounted) return;
    if (!result.ok) {
      setState(() => _fault = result.reason ?? 'Could not open that setting.');
    }
    await _load();
  }

  @override
  Widget build(BuildContext context) {
    final device = _device;
    if (device == null) {
      return LockinScaffold(
        title: widget.title,
        onBack: () => settingsBack(context),
        body: Center(child: Text(_fault ?? 'Reading this Mac.')),
      );
    }
    final reported = device.provisioning.steps;
    return SetupScreen(
      title: widget.title,
      onBack: () => settingsBack(context),
      steps: setupViews(reported),
      footnote: 'These permissions stay on this computer. Nothing here is sent off the device.',
      notice:
          _fault ??
          'You can write rules first. They will not hold until these are on.',
      onStep: (index) => unawaited(_open(index, setupIds(reported))),
    );
  }
}

String _locationBanner(
  ({bool granted, bool geoclueAvailable, String detail}) status,
) {
  final note = status.detail.trim();
  if (!status.geoclueAvailable) {
    if (note.isEmpty) {
      return 'GeoClue2 needs to be enabled. Lock-In reads location locally on this computer for Places and geofence rules. $_archGeoclueHint';
    }
    final lower = note.toLowerCase();
    if (lower.contains('pacman') || lower.contains('geoclue.service')) {
      return note;
    }
    return '$note $_archGeoclueHint';
  }
  if (note.isNotEmpty) return note;
  if (status.granted) {
    return 'GeoClue2 is available. Location stays on this computer.';
  }
  return 'GeoClue2 is available. Turn location on to use Places and geofence rules.';
}
