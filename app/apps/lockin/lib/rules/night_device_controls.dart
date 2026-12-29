import 'dart:async';
import 'dart:typed_data';

import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

import 'cross_device_apps.dart';
import 'site_favicon_cache.dart';

class NightDeviceDraft {
  const NightDeviceDraft({this.plan, this.error});

  final NightPlan? plan;
  final String? error;
}

class NightDeviceControls extends ConsumerStatefulWidget {
  const NightDeviceControls({
    super.key,
    required this.status,
    required this.onSave,
    this.onBindRead,
    this.onToggleDeviceEnabled,
    this.websiteFilteringAvailable,
  });

  final NightStatus? status;
  final Future<bool> Function(NightPlan plan) onSave;
  final void Function(NightDeviceDraft Function() read)? onBindRead;
  final Future<bool?> Function(bool nextEnabled)? onToggleDeviceEnabled;
  final bool? websiteFilteringAvailable;

  @override
  ConsumerState<NightDeviceControls> createState() =>
      _NightDeviceControlsState();
}

class _NightDeviceControlsState extends ConsumerState<NightDeviceControls> {
  late final _plan = widget.status?.devicePlan.deepCopy() ?? NightPlan();
  late final _setup = _plan.deviceSetup.deepCopy();
  late var _lights = _setup.overrideSchedule
      ? _plan.lightsOutMinute
      : widget.status?.schedule.lightsOutMinute ?? 21 * 60;
  late var _wake = _setup.overrideSchedule
      ? _plan.wakeMinute
      : widget.status?.schedule.wakeMinute ?? 7 * 60;
  final _icons = <String, Uint8List>{};
  final _siteIcons = <String, Uint8List>{};
  final _nsfwHosts = <String>{};
  final _labels = <String, String>{};
  String? _error;

  @override
  void initState() {
    super.initState();
    widget.onBindRead?.call(_currentDraft);
    unawaited(_loadFaces());
  }

  Future<void> _loadFaces() async {
    final faces = await loadAppFaces(ref);
    if (!mounted) return;
    setState(() {
      _icons.addAll(faces.icons);
      _labels.addAll(faces.labels);
    });
    await _loadSiteIcons();
  }

  Future<void> _loadSiteIcons() async {
    final hosts = [for (final s in _setup.sites) s.key];
    if (hosts.isEmpty) return;
    final resolved = await loadSafeWebsiteIcons(ref, hosts, appIcons: _icons);
    if (!mounted) return;
    if (resolved.icons.isEmpty && resolved.nsfwHosts.isEmpty) return;
    setState(() {
      _siteIcons.addAll(resolved.icons);
      _nsfwHosts.addAll(resolved.nsfwHosts);
    });
  }

  bool get _hasSchedule => widget.status?.hasSchedule() ?? false;
  bool get _legacy =>
      _setup.targetMode == NightTargetMode.NIGHT_TARGET_MODE_LEGACY_PHONE;
  bool get _allowOnly =>
      _legacy ||
      _setup.targetMode == NightTargetMode.NIGHT_TARGET_MODE_ALLOW_SELECTED;

  Future<void> _addTargets() async {
    final existing = <RuleTarget>[
      for (final app in _setup.apps)
        RuleTarget(
          name: _labels[app.key] ?? _label(app),
          package: app.key,
          kind: 'app',
          extensionId: app.extensionId.isEmpty
              ? 'lockin.builtin.apps'
              : app.extensionId,
          icon: PopularTargets.iconFor(app.key),
          image: lookupAppIcon(_icons, app.key),
        ),
      for (final site in _setup.sites)
        RuleTarget(
          name: _label(site),
          package: site.key,
          kind: 'host',
          extensionId: site.extensionId.isEmpty
              ? 'lockin.builtin.web'
              : site.extensionId,
          icon: targetIconFor(
            kind: 'host',
            id: site.key,
            title: _label(site),
            suspectedNsfw: _isNsfwSite(site.key),
          ),
          image: _isNsfwSite(site.key)
              ? null
              : (_siteIcons[site.key] ?? lookupAppIcon(_icons, site.key)),
        ),
    ];
    final targets = await context.push<List<RuleTarget>>(
      '/targets?device=local',
      extra: existing,
    );
    if (!mounted || targets == null) return;
    setState(() {
      _setup.apps.clear();
      _setup.sites.clear();
      for (final target in targets) {
        final site = target.kind == 'host';
        if (!site && target.kind != 'app') continue;
        if (!site && target.image != null && target.image!.isNotEmpty) {
          _icons[target.id] = target.image!;
        }
        if (site && target.image != null && target.image!.isNotEmpty) {
          _siteIcons[target.id] = target.image!;
        }
        if (!site && target.name.isNotEmpty) {
          _labels[target.id] = target.name;
        }
        final list = site ? _setup.sites : _setup.apps;
        if (list.any((ref) => ref.key == target.id)) continue;
        list.add(
          SelectorRef(
            extensionId: site ? 'lockin.builtin.web' : 'lockin.builtin.apps',
            kind: site ? 'host' : 'app',
            key: target.id,
            label: target.name,
          ),
        );
      }
    });
  }

  Future<void> _pick(bool lights) async {
    final value = await pickClock(context, lights ? _lights : _wake);
    if (mounted && value != null) {
      setState(() => lights ? _lights = value : _wake = value);
    }
  }

  NightDeviceDraft _currentDraft() {
    if (_setup.overrideSchedule && _lights == _wake) {
      return const NightDeviceDraft(
        error: 'Choose different lights-out and wake times for this device.',
      );
    }
    final next = _plan.deepCopy()
      ..enabled = false
      ..deviceSetup = _setup.deepCopy()
      ..lightsOutMinute = _setup.overrideSchedule ? _lights : 0
      ..wakeMinute = _setup.overrideSchedule ? _wake : 0;
    if (_legacy) {
      next.allowed
        ..clear()
        ..addAll(_setup.apps)
        ..addAll(_setup.sites);
    }
    return NightDeviceDraft(plan: next);
  }

  Future<void> _toggleEnabled(bool value) async {
    final hook = widget.onToggleDeviceEnabled;
    if (hook != null) {
      final applied = await hook(value);
      if (!mounted || applied != true) return;
    }
    setState(() => _setup.enabled = value);
  }

  @override
  Widget build(BuildContext context) => NightDevicePanel(
    hasSchedule: _hasSchedule,
    enabled: _setup.enabled,
    useLocalHours: _setup.overrideSchedule,
    lightsOut: _lights,
    wake: _wake,
    allowOnly: _allowOnly,
    apps: _setup.apps.map(_label).toList(),
    appItems: [
      for (final ref in _setup.apps)
        NightTargetChip(
          id: ref.key,
          label: _labels[ref.key] ?? _label(ref),
          image: lookupAppIcon(_icons, ref.key),
        ),
    ],
    sites: _setup.sites.map(_label).toList(),
    siteItems: [
      for (final site in _setup.sites)
        NightTargetChip(
          id: site.key,
          label: _label(site),
          icon: targetIconFor(
            kind: 'host',
            id: site.key,
            title: _label(site),
            suspectedNsfw: _isNsfwSite(site.key),
          ),
          tone: targetToneFor(
            kind: 'host',
            id: site.key,
            title: _label(site),
            suspectedNsfw: _isNsfwSite(site.key),
          ),
          image: _isNsfwSite(site.key)
              ? null
              : (_siteIcons[site.key] ?? lookupAppIcon(_icons, site.key)),
        ),
    ],
    onEnabled: (value) => unawaited(_toggleEnabled(value)),
    onLocalHours: (value) => setState(() => _setup.overrideSchedule = value),
    onPickTime: (lights) => unawaited(_pick(lights)),
    onAllowOnly: (allowOnly) => setState(() {
      _setup.targetMode = allowOnly
          ? NightTargetMode.NIGHT_TARGET_MODE_ALLOW_SELECTED
          : NightTargetMode.NIGHT_TARGET_MODE_BLOCK_SELECTED;
    }),
    onChoose: () => unawaited(_addTargets()),
    onRemove: (site, index) =>
        setState(() => (site ? _setup.sites : _setup.apps).removeAt(index)),
    websiteFilteringAvailable: widget.websiteFilteringAvailable,
    error: _error,
  );

  bool _isNsfwSite(String key) {
    if (_nsfwHosts.contains(key)) return true;
    final norm = normalizeWebsiteHost(key);
    return (norm != null && _nsfwHosts.contains(norm)) ||
        isSuspectedNsfwHostLocal(key);
  }

  String _label(SelectorRef selector) =>
      selector.label.isEmpty ? selector.key : selector.label;
}
