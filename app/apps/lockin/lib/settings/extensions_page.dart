import 'dart:async';
import 'dart:convert';

import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

import '../data/host_events.dart';
import '../data/providers.dart';
import '../rules/decode.dart';
import 'extension_catalog.dart';
import 'settings_page.dart';

/// Packs the phone installs itself. They are not listed in the catalog.
const coreSurfaceIds = <String>{
  'lockin.builtin.apps',
  'lockin.builtin.web',
  'lockin.builtin.quick_settings',
  'lockin.builtin.settings_guard',
};

class ExtensionsPage extends ConsumerStatefulWidget {
  const ExtensionsPage({super.key});

  @override
  ConsumerState<ExtensionsPage> createState() => _ExtensionsPageState();
}

class _ExtensionsPageState extends ConsumerState<ExtensionsPage> {
  List<ExtensionRow>? _installed;
  List<ExtensionRow> _available = const [];
  String? _fault;
  String? _confirming;
  String? _choosing;
  String? _chosenPrecision;
  var _replacing = false;
  StreamSubscription<Uint8List>? _bundles;

  @override
  void initState() {
    super.initState();
    _bundles = bundleEvents.stream.listen((_) {
      if (mounted) unawaited(_load());
    });
    unawaited(_load());
  }

  @override
  void dispose() {
    unawaited(_bundles?.cancel());
    super.dispose();
  }

  Future<String> _loadCatalogJson() async {
    final data = await rootBundle.load(extensionCatalogAsset);
    return utf8.decode(
      data.buffer.asUint8List(data.offsetInBytes, data.lengthInBytes),
    );
  }

  Future<void> _load() async {
    try {
      final catalog = catalogEntries(await _loadCatalogJson());
      final catalogById = <String, CatalogEntry>{
        for (final entry in catalog) entry.manifest.id: entry,
      };
      final bytes = await ref.read(policyRepoProvider).readBundle();
      final bundle = decodeBundle(bytes);
      if (!mounted) return;
      final installedIds = <String>{
        for (final row in bundle.extensions)
          if (_listed(row)) row.manifest.id,
      };
      setState(() {
        _installed = [
          for (final row in bundle.extensions)
            if (_listed(row)) _installedRow(row, catalogById[row.manifest.id]),
        ];
        _available = [
          for (final entry in catalog)
            if (!installedIds.contains(entry.manifest.id))
              ExtensionRow(
                id: entry.manifest.id,
                name: entry.manifest.displayName,
                version: entry.manifest.version,
                origin: originLabel(entry.manifest.origin),
                classLabel: classLabel(entry.manifest.extensionClass),
                permissions: entry.manifest.permissions.join(', '),
                description: entry.manifest.description,
                signalNames: _signalNames(entry.manifest.signals),
                packageCount: entry.pack.packageIds.length,
                hasSettings: _settingsPath(entry.manifest.id) != null,
                wip: isWipExtension(entry.manifest.id),
                wipNote: wipExtensionNote(entry.manifest.id),
              ),
        ];
        _fault = null;
        _confirming = null;
        _choosing = null;
        _chosenPrecision = null;
        _replacing = false;
      });
    } catch (_) {
      if (!mounted) return;
      setState(() => _fault = 'Could not read extensions.');
    }
  }

  bool _listed(InstalledExtension row) {
    if (!row.hasManifest() || row.manifest.id.isEmpty) return false;
    final id = row.manifest.id;
    if (coreSurfaceIds.contains(id) ||
        id.startsWith('lockin.builtin.') ||
        id.startsWith('lockin.phone.') ||
        row.manifest.origin == ExtensionOrigin.EXTENSION_ORIGIN_BUILTIN) {
      return false;
    }
    return true;
  }

  ExtensionRow _installedRow(InstalledExtension row, CatalogEntry? fallback) {
    final manifest = row.manifest;
    final removable = canRemoveExtension(manifest.id, manifest.origin);
    final description = manifest.description.trim().isNotEmpty
        ? manifest.description
        : (fallback?.manifest.description ?? '');
    final permissions = manifest.permissions.isNotEmpty
        ? manifest.permissions
        : (fallback?.manifest.permissions ?? const <String>[]);
    final signals = manifest.signals.isNotEmpty
        ? manifest.signals
        : (fallback?.manifest.signals ?? const <SignalSpec>[]);
    return ExtensionRow(
      id: manifest.id,
      name: manifest.displayName.isEmpty ? manifest.id : manifest.displayName,
      version: manifest.version,
      origin: originLabel(manifest.origin),
      classLabel: removable ? classLabel(manifest.extensionClass) : '',
      permissions: permissions.join(', '),
      description: description,
      removable: removable,
      walkOn: _walkOn(manifest.id, row.config),
      precision: _precision(manifest.id, row.config),
      namidaBlockAll: _namidaBlockAll(manifest.id, row.config),
      namidaNoVideo: _namidaNoVideo(manifest.id, row.config),
      signalNames: _signalNames(signals),
      packageCount: _packageCount(row.config, fallback),
      hasSettings: _settingsPath(manifest.id) != null,
      wip: isWipExtension(manifest.id),
      wipNote: wipExtensionNote(manifest.id),
    );
  }

  List<String> _signalNames(List<SignalSpec> signals) {
    return [
      for (final signal in signals)
        signal.displayName.isNotEmpty ? signal.displayName : signal.id,
    ];
  }

  int _packageCount(List<int> config, CatalogEntry? fallback) {
    if (config.isNotEmpty) {
      try {
        final count = ExtensionPack.fromBuffer(config).packageIds.length;
        if (count > 0) return count;
      } catch (_) {}
    }
    return fallback?.pack.packageIds.length ?? 0;
  }

  String? _settingsPath(String id) {
    if (id == 'lock-in.extension.download_protection') {
      return '/settings/download-protection';
    }
    if (id == 'lock-in.extension.driving') return '/settings/driving';
    if (id == namidaExtensionId) return '/settings/extension-settings';
    if (id == 'lock-in.extension.calendar') return '/settings/calendar';
    if (id == 'lockin.user.browser.firefox' ||
        id.startsWith('lock-in.extension.browser.')) {
      return '/settings/browsers';
    }
    return null;
  }

  Future<void> _openSettings(String id) async {
    final path = _settingsPath(id);
    if (path == null) return;
    await context.push(path);
    if (!mounted) return;
    await _load();
  }

  bool? _walkOn(String id, List<int> config) {
    if (id != 'lockin.user.browser.firefox' &&
        !id.startsWith('lock-in.extension.browser.')) {
      return null;
    }
    if (config.isEmpty) return false;
    try {
      final pack = ExtensionPack.fromBuffer(config);
      return pack.choices.any((choice) => choice.key == 'walk');
    } catch (_) {
      return false;
    }
  }

  String _precision(String id, List<int> config) {
    if (id != adultScreenId || config.isEmpty) return '';
    try {
      return AdultScreenWeights.fromWire(
            AdultScreenInstall.fromBuffer(config).variant,
          )?.name ??
          '';
    } catch (_) {
      return '';
    }
  }

  bool? _namidaBlockAll(String id, List<int> config) {
    if (id != namidaExtensionId) return null;
    final install = _namidaInstall(config);
    if (install == null) return false;
    return install.downloadGuard ==
        NamidaDownloadGuard.NAMIDA_DOWNLOAD_GUARD_BLOCK_ALL;
  }

  bool? _namidaNoVideo(String id, List<int> config) {
    if (id != namidaExtensionId) return null;
    return _namidaInstall(config)?.audioOnly ?? true;
  }

  NamidaInstall? _namidaInstall(List<int> config) {
    if (config.isEmpty) {
      return NamidaInstall(
        appId: namidaPackageId,
        audioOnly: true,
        deleteVideoDownloads: true,
        downloadGuard: NamidaDownloadGuard.NAMIDA_DOWNLOAD_GUARD_AUDIO_ONLY,
      );
    }
    try {
      return NamidaInstall.fromBuffer(config);
    } catch (_) {
      return null;
    }
  }

  Future<void> _install(String id) async {
    if (id == adultScreenId) {
      setState(() {
        _choosing = id;
        _chosenPrecision = null;
        _replacing = false;
        _confirming = null;
      });
      return;
    }
    try {
      final catalog = catalogEntries(await _loadCatalogJson());
      final entry = catalog.where((item) => item.manifest.id == id).firstOrNull;
      if (entry == null) {
        setState(() => _fault = 'That pack is not in the catalog.');
        return;
      }
      final config = id == namidaExtensionId
          ? NamidaInstall(
              appId: namidaPackageId,
              audioOnly: true,
              deleteVideoDownloads: true,
              downloadGuard:
                  NamidaDownloadGuard.NAMIDA_DOWNLOAD_GUARD_AUDIO_ONLY,
            ).writeToBuffer()
          : entry.pack.writeToBuffer();
      final result = await ref
          .read(policyRepoProvider)
          .installExtension(entry.manifest.writeToBuffer(), config);
      if (!mounted) return;
      if (!result.ok) {
        setState(() => _fault = result.reason ?? 'Could not install.');
        return;
      }
      await _load();
    } catch (_) {
      if (!mounted) return;
      setState(() => _fault = 'Could not install.');
    }
  }

  Future<void> _setNamidaBlockAll(String id) async {
    if (id != namidaExtensionId) return;
    final current = _installed?.where((row) => row.id == id).firstOrNull;
    if (current?.namidaBlockAll == null) return;
    try {
      final catalog = catalogEntries(await _loadCatalogJson());
      final entry = catalog.where((item) => item.manifest.id == id).firstOrNull;
      if (entry == null) return;
      final blockAll = current!.namidaBlockAll != true;
      final bytes = await ref.read(policyRepoProvider).readBundle();
      final stored = decodeBundle(bytes).extensions
          .where((row) => row.manifest.id == namidaExtensionId)
          .firstOrNull;
      final audioOnly = stored == null
          ? true
          : (_namidaInstall(stored.config)?.audioOnly ?? true);
      final result = await ref
          .read(policyRepoProvider)
          .installExtension(
            entry.manifest.writeToBuffer(),
            NamidaInstall(
              appId: namidaPackageId,
              audioOnly: audioOnly,
              deleteVideoDownloads: !blockAll,
              downloadGuard: blockAll
                  ? NamidaDownloadGuard.NAMIDA_DOWNLOAD_GUARD_BLOCK_ALL
                  : NamidaDownloadGuard.NAMIDA_DOWNLOAD_GUARD_AUDIO_ONLY,
            ).writeToBuffer(),
          );
      if (!mounted) return;
      if (!result.ok) {
        setState(
          () => _fault = result.reason ?? 'Could not save download guard.',
        );
        return;
      }
      await _load();
    } catch (_) {
      if (!mounted) return;
      setState(() => _fault = 'Could not save download guard.');
    }
  }

  Future<void> _setWalk(String id) async {
    final current = _installed?.where((row) => row.id == id).firstOrNull;
    if (current?.walkOn == null) return;
    try {
      final catalog = catalogEntries(await _loadCatalogJson());
      final entry = catalog.where((item) => item.manifest.id == id).firstOrNull;
      if (entry == null) return;
      final pack = entry.pack.deepCopy()..choices.clear();
      if (current!.walkOn == false) {
        pack.choices.add(ExtensionChoice(key: 'walk', label: 'URL walk'));
      }
      final result = await ref
          .read(policyRepoProvider)
          .installExtension(
            entry.manifest.writeToBuffer(),
            pack.writeToBuffer(),
          );
      if (!mounted) return;
      if (!result.ok) {
        setState(() => _fault = result.reason ?? 'Could not save the walk.');
        return;
      }
      await _load();
    } catch (_) {
      if (!mounted) return;
      setState(() => _fault = 'Could not save the walk.');
    }
  }

  Future<void> _download() async {
    final weights = AdultScreenWeights.fromWire(_chosenPrecision);
    if (weights == null) return;
    try {
      final catalog = catalogEntries(await _loadCatalogJson());
      final entry = catalog
          .where((item) => item.manifest.id == adultScreenId)
          .firstOrNull;
      if (entry == null) {
        setState(() => _fault = 'That pack is not in the catalog.');
        return;
      }
      final result = await ref
          .read(policyRepoProvider)
          .installExtension(
            entry.manifest.writeToBuffer(),
            AdultScreenInstall(variant: weights.name).writeToBuffer(),
          );
      if (!mounted) return;
      if (!result.ok) {
        setState(() {
          _fault = result.reason ?? 'Could not install.';
          _choosing = null;
          _chosenPrecision = null;
        });
        return;
      }
      await _load();
    } catch (_) {
      if (!mounted) return;
      setState(() {
        _fault = 'Could not install.';
        _choosing = null;
      });
    }
  }

  Future<void> _remove() async {
    final id = _confirming;
    if (id == null) return;
    final result = await ref.read(policyRepoProvider).removeExtension(id);
    if (!mounted) return;
    if (result.challengeId != null) {
      setState(() => _confirming = null);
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
        _confirming = null;
        _fault = result.reason ?? 'Could not remove.';
      });
      return;
    }
    await _load();
  }

  @override
  Widget build(BuildContext context) {
    final installed = _installed;
    if (installed == null) {
      return LockinScaffold(
        title: 'Extensions',
        onBack: () => settingsBack(context),
        body: _fault != null
            ? Padding(
                padding: const EdgeInsets.all(20),
                child: NoticeBanner(tone: NoticeTone.warning, message: _fault!),
              )
            : const Center(child: LockinBusy(label: 'Loading extensions.')),
      );
    }
    final confirming = _confirming;
    ExtensionRow? sheet;
    if (confirming != null) {
      final match = installed.where((row) => row.id == confirming);
      if (match.isNotEmpty && match.first.removable) sheet = match.first;
    }
    return ExtensionsScreen(
      installed: installed,
      available: _available,
      confirming: sheet,
      fault: _fault,
      onBack: () => settingsBack(context),
      onInstall: (id) => unawaited(_install(id)),
      onAskRemove: (id) => setState(() => _confirming = id),
      onConfirmRemove: () => unawaited(_remove()),
      onCancelRemove: () => setState(() => _confirming = null),
      onWalk: (id) => unawaited(_setWalk(id)),
      onNamidaBlockAll: (id) => unawaited(_setNamidaBlockAll(id)),
      onOpenSettings: (id) => unawaited(_openSettings(id)),
      onCreateRule: (id) => unawaited(context.push('/rules/new')),
      choosing: _choosing,
      chosenPrecision: _chosenPrecision,
      replacing: _replacing,
      onPickPrecision: (name) => setState(() => _chosenPrecision = name),
      onDownload: () => unawaited(_download()),
      onCancelChoose: () => setState(() {
        _choosing = null;
        _chosenPrecision = null;
      }),
      onChangePrecision: (id) => setState(() {
        _choosing = id;
        _chosenPrecision = null;
        _replacing = true;
        _confirming = null;
      }),
    );
  }
}
