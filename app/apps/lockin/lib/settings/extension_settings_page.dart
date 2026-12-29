import 'dart:async';
import 'dart:convert';

import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

import '../data/providers.dart';
import '../platform/capabilities.dart';
import '../rules/decode.dart';
import 'extension_catalog.dart';
import 'settings_page.dart';

class ExtensionSettingsPage extends ConsumerStatefulWidget {
  const ExtensionSettingsPage({super.key});

  @override
  ConsumerState<ExtensionSettingsPage> createState() =>
      _ExtensionSettingsPageState();
}

class _ExtensionSettingsPageState extends ConsumerState<ExtensionSettingsPage> {
  var _ready = false;
  var _installed = false;
  var _noVideo = false;
  var _blockAll = false;
  String? _fault;

  @override
  void initState() {
    super.initState();
    unawaited(_load());
  }

  Future<void> _load() async {
    try {
      final bundle = decodeBundle(
        await ref.read(policyRepoProvider).readBundle(),
      );
      if (!mounted) return;
      final row = _namidaRow(bundle);
      final install = _installOf(row);
      setState(() {
        _installed = row != null;
        _noVideo = install?.audioOnly ?? false;
        _blockAll =
            install?.downloadGuard ==
            NamidaDownloadGuard.NAMIDA_DOWNLOAD_GUARD_BLOCK_ALL;
        _ready = true;
        _fault = null;
      });
    } catch (_) {
      if (!mounted) return;
      setState(() {
        _ready = true;
        _fault = 'Could not read extension settings.';
      });
    }
  }

  InstalledExtension? _namidaRow(PolicyBundle bundle) {
    for (final row in bundle.extensions) {
      if (row.hasManifest() && row.manifest.id == namidaExtensionId) {
        return row;
      }
    }
    return null;
  }

  NamidaInstall? _installOf(InstalledExtension? row) {
    if (row == null) return null;
    if (row.config.isEmpty) {
      return NamidaInstall(
        appId: namidaPackageId,
        audioOnly: true,
        deleteVideoDownloads: true,
        downloadGuard: NamidaDownloadGuard.NAMIDA_DOWNLOAD_GUARD_AUDIO_ONLY,
      );
    }
    try {
      return NamidaInstall.fromBuffer(row.config);
    } catch (_) {
      return NamidaInstall(
        appId: namidaPackageId,
        audioOnly: true,
        deleteVideoDownloads: true,
        downloadGuard: NamidaDownloadGuard.NAMIDA_DOWNLOAD_GUARD_AUDIO_ONLY,
      );
    }
  }

  Future<void> _save({required bool noVideo, required bool blockAll}) async {
    setState(() {
      _noVideo = noVideo;
      _blockAll = blockAll;
      _installed = true;
    });
    try {
      final data = await rootBundle.load(extensionCatalogAsset);
      final catalog = catalogEntries(
        utf8.decode(
          data.buffer.asUint8List(data.offsetInBytes, data.lengthInBytes),
        ),
      );
      final entry = catalog
          .where((item) => item.manifest.id == namidaExtensionId)
          .firstOrNull;
      if (entry == null) {
        setState(() => _fault = 'Namida is not in the catalog.');
        await _load();
        return;
      }
      final config = NamidaInstall(
        appId: namidaPackageId,
        audioOnly: noVideo,
        deleteVideoDownloads: !blockAll,
        downloadGuard: blockAll
            ? NamidaDownloadGuard.NAMIDA_DOWNLOAD_GUARD_BLOCK_ALL
            : NamidaDownloadGuard.NAMIDA_DOWNLOAD_GUARD_AUDIO_ONLY,
      );
      final saved = await ref
          .read(policyRepoProvider)
          .installExtension(
            entry.manifest.writeToBuffer(),
            config.writeToBuffer(),
          );
      if (!mounted) return;
      if (!saved.ok) {
        setState(() => _fault = saved.reason ?? 'Could not save Namida.');
        await _load();
        return;
      }
      setState(() => _fault = null);
    } catch (_) {
      if (!mounted) return;
      setState(() => _fault = 'Could not save Namida.');
      await _load();
    }
  }

  @override
  Widget build(BuildContext context) {
    if (!_ready) {
      return LockinScaffold(
        title: 'Extension Settings',
        onBack: () => settingsBack(context),
        body: const Center(child: LockinBusy(label: 'Reading settings.')),
      );
    }
    return ExtensionSettingsScreen(
      onBack: () => settingsBack(context),
      showDriving: PlatformCapabilities.supportsDrivingGps,
      namidaInstalled: _installed,
      noVideo: _noVideo,
      blockAllDownloads: _blockAll,
      fault: _fault,
      onDownloadProtection: () =>
          unawaited(context.push('/settings/download-protection')),
      onDriving: () => unawaited(context.push('/settings/driving')),
      onNoVideo: (value) =>
          unawaited(_save(noVideo: value, blockAll: _blockAll)),
      onBlockAllDownloads: (value) =>
          unawaited(_save(noVideo: _noVideo, blockAll: value)),
    );
  }
}
