import 'dart:async';
import 'dart:typed_data';

import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

import '../data/providers.dart';
import '../rules/decode.dart';
import 'clock.dart';
import 'open_apps.dart';
import 'settings_page.dart';

class AlwaysOpenPage extends ConsumerStatefulWidget {
  const AlwaysOpenPage({super.key});

  @override
  ConsumerState<AlwaysOpenPage> createState() => _AlwaysOpenPageState();
}

class _AlwaysOpenPageState extends ConsumerState<AlwaysOpenPage> {
  OpenAppGroup? _group;
  List<PickedApp> _picker = const [];
  List<String> _curated = const [];
  bool _adding = false;
  String? _fault;
  bool _busy = false;

  @override
  void initState() {
    super.initState();
    unawaited(_load());
  }

  Future<void> _load() async {
    try {
      final curated = await loadCuratedOpenAppIds();
      final bytes = await ref.read(policyRepoProvider).readBundle();
      final bundle = bytes.isEmpty
          ? PolicyBundle()
          : PolicyBundle.fromBuffer(bytes);
      final apps = bundle.hasApps() ? bundle.apps : AppsConfig();
      final installedBytes = await ref.read(deviceRepoProvider).installedApps();
      final installed = decodeApps(installedBytes);
      final labels = {
        for (final app in installed.apps) app.packageName: app.label,
      };
      final icons = <String, Uint8List?>{
        for (final app in installed.apps)
          if (app.packageName.isNotEmpty && app.icon.isNotEmpty)
            app.packageName: Uint8List.fromList(app.icon),
      };
      final pinned = apps.pinnedOpenAppIds.toSet();
      if (!mounted) return;
      setState(() {
        _curated = curated;
        _group = groupOpenApps(
          pinned: apps.pinnedOpenAppIds,
          userOpen: apps.userOpenAppIds,
          dismissed: apps.dismissedOpenAppIds,
          installed: labels,
          curated: curated,
          icons: icons,
        );
        _picker = [
          for (final app in installed.apps)
            if (app.packageName.isNotEmpty && !pinned.contains(app.packageName))
              PickedApp(
                packageName: app.packageName,
                label: app.label.isEmpty ? app.packageName : app.label,
                image: icons[app.packageName],
              ),
        ];
        _fault = null;
      });
    } catch (_) {
      if (!mounted) return;
      setState(() => _fault = 'Could not read this phone.');
    }
  }

  Future<void> _change(
    String packageName,
    String label, {
    required bool include,
    required bool defaultApp,
  }) async {
    if (_busy) return;
    setState(() => _busy = true);
    final result = await ref
        .read(policyRepoProvider)
        .commitOpenApp(
          packageId: packageName,
          label: label,
          include: include,
          defaultApp: defaultApp,
          nowUnixMs: ref.read(settingsClockProvider)(),
        );
    if (!mounted) return;
    if (result.challengeId != null) {
      setState(() {
        _busy = false;
        _adding = false;
      });
      final location = Uri(
        path: '/settings/edit-challenge',
        queryParameters: {
          'id': result.challengeId ?? '',
          'kind': result.challengeKind ?? '',
          'sentence': result.sentence ?? '',
          'entity': result.entity,
        },
      ).toString();
      await context.push(location);
      if (!mounted) return;
      await _load();
      return;
    }
    if (!result.ok) {
      setState(() {
        _busy = false;
        _fault = result.reason ?? 'Could not change that app.';
      });
      return;
    }
    setState(() {
      _busy = false;
      _adding = false;
    });
    await _load();
  }

  @override
  Widget build(BuildContext context) {
    final group = _group;
    if (group == null) {
      return LockinScaffold(
        title: 'Never Block',
        onBack: () => settingsBack(context),
        body: Center(
          child: Text(
            _fault ?? 'Reading this phone.',
            style: LockinType.body(LockinPalette.of(context)),
          ),
        ),
      );
    }
    return AlwaysOpenScreen(
      requiredApps: group.requiredApps,
      defaults: group.defaults,
      added: group.added,
      adding: _adding,
      pickerApps: _picker,
      fault: _fault,
      onBack: () => settingsBack(context),
      onStartAdd: () => setState(() => _adding = true),
      onCancelAdd: () => setState(() => _adding = false),
      onPick: (app) => unawaited(
        _change(
          app.packageName,
          app.label,
          include: true,
          defaultApp: curatedOpenPackage(app.packageName, _curated),
        ),
      ),
      onRemove: (app) => unawaited(
        _change(
          app.packageName,
          app.label,
          include: false,
          defaultApp: curatedOpenPackage(app.packageName, _curated),
        ),
      ),
      onRestore: (app) => unawaited(
        _change(app.packageName, app.label, include: true, defaultApp: true),
      ),
    );
  }
}
