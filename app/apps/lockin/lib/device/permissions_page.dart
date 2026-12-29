import 'dart:async';

import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

import '../data/providers.dart';
import '../platform/capabilities.dart';
import '../settings/settings_page.dart';
import 'facts.dart';

/// Same stage UI as Setup. Kept as its own route for health and rule review.
class PermissionsPage extends ConsumerStatefulWidget {
  const PermissionsPage({super.key});

  @override
  ConsumerState<PermissionsPage> createState() => _PermissionsPageState();
}

class _PermissionsPageState extends ConsumerState<PermissionsPage> {
  late final AppLifecycleListener _lifecycle;
  DeviceState? _device;
  String? _fault;

  @override
  void initState() {
    super.initState();
    _lifecycle = AppLifecycleListener(onResume: () => unawaited(_load()));
    unawaited(_load());
  }

  @override
  void dispose() {
    _lifecycle.dispose();
    super.dispose();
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
      setState(
        () => _fault =
            'Could not read permissions on ${PlatformCapabilities.deviceNoun}.',
      );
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
        title: 'Permissions',
        onBack: () => settingsBack(context),
        body: Center(
          child: Text(_fault ?? 'Reading ${PlatformCapabilities.deviceNoun}.'),
        ),
      );
    }
    final reported = device.provisioning.steps;
    final fault = _fault;
    final owner = device.provisioning.deviceOwner;
    return SetupScreen(
      title: 'Permissions',
      onBack: () => settingsBack(context),
      steps: setupViews(reported, deviceOwner: owner),
      notice:
          fault ??
          'You can write rules first. They will not hold until these are on.',
      onStep: (index) {
        final ids = setupIds(reported);
        if (index >= 0 &&
            index < ids.length &&
            ids[index] == 'device_admin' &&
            owner) {
          unawaited(context.push('/settings/decommission'));
        } else {
          unawaited(_open(index, ids));
        }
      },
    );
  }
}
