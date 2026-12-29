import 'dart:async';

import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:lockin_enforcer/lockin_enforcer.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

import '../data/providers.dart';
import '../rules/decode.dart';
import 'settings_page.dart';

class DrivingSettingsPage extends ConsumerStatefulWidget {
  const DrivingSettingsPage({super.key});

  @override
  ConsumerState<DrivingSettingsPage> createState() =>
      _DrivingSettingsPageState();
}

class _DrivingSettingsPageState extends ConsumerState<DrivingSettingsPage> {
  DrivingConfig _config = DrivingConfig();
  late final TextEditingController _pack;
  var _ready = false;
  String? _fault;

  @override
  void initState() {
    super.initState();
    _pack = TextEditingController();
    unawaited(_load());
  }

  @override
  void dispose() {
    _pack.dispose();
    super.dispose();
  }

  Future<void> _load() async {
    try {
      final bundle = decodeBundle(
        await ref.read(policyRepoProvider).readBundle(),
      );
      if (!mounted) return;
      final config = bundle.hasDriving() ? bundle.driving : DrivingConfig();
      _pack.text = config.packId;
      setState(() {
        _config = config;
        _ready = true;
        _fault = null;
      });
    } catch (error) {
      if (!mounted) return;
      setState(() {
        _fault = shownError(error);
        _ready = true;
      });
    }
  }

  Future<void> _save(DrivingConfig next) async {
    next.packId = _pack.text.trim();
    setState(() => _config = next);
    try {
      final repo = ref.read(policyRepoProvider);
      final bundle = decodeBundle(await repo.readBundle());
      bundle.driving = next;
      final saved = await repo.restoreBundle(bundle.writeToBuffer());
      if (!mounted) return;
      if (!saved.ok) {
        final reason = saved.reason?.trim();
        setState(() {
          _fault = (reason == null || reason.isEmpty)
              ? 'Save refused'
              : shownError(reason);
        });
        return;
      }
      await Enforcer().refreshDriving();
      setState(() => _fault = null);
    } catch (error) {
      if (!mounted) return;
      setState(() => _fault = shownError(error));
    }
  }

  DrivingTripMode get _tripMode => switch (_config.manualTrip) {
    ManualTripOverride.MANUAL_TRIP_OVERRIDE_DRIVING => DrivingTripMode.driving,
    ManualTripOverride.MANUAL_TRIP_OVERRIDE_NOT_DRIVING =>
      DrivingTripMode.notDriving,
    _ => DrivingTripMode.auto,
  };

  ManualTripOverride _protoTrip(DrivingTripMode mode) => switch (mode) {
    DrivingTripMode.driving => ManualTripOverride.MANUAL_TRIP_OVERRIDE_DRIVING,
    DrivingTripMode.notDriving =>
      ManualTripOverride.MANUAL_TRIP_OVERRIDE_NOT_DRIVING,
    DrivingTripMode.auto => ManualTripOverride.MANUAL_TRIP_OVERRIDE_UNSPECIFIED,
  };

  @override
  Widget build(BuildContext context) {
    if (!_ready) {
      return DrivingLoading(onBack: () => settingsBack(context));
    }
    return DrivingScreen(
      capKmh: _config.capKmh == 0 ? 120 : _config.capKmh,
      graceKmh: _config.graceKmh == 0 ? 10 : _config.graceKmh,
      liveLimits: _config.liveLimits,
      passengerMode: _config.passengerMode,
      tripMode: _tripMode,
      packId: _config.packId,
      packController: _pack,
      fault: _fault,
      onLiveLimitsChanged: (value) =>
          unawaited(_save(_config.deepCopy()..liveLimits = value)),
      onPassengerModeChanged: (value) =>
          unawaited(_save(_config.deepCopy()..passengerMode = value)),
      onTripModeChanged: (mode) =>
          unawaited(_save(_config.deepCopy()..manualTrip = _protoTrip(mode))),
      onSavePack: () => unawaited(_save(_config.deepCopy())),
      onBack: () => settingsBack(context),
    );
  }
}
