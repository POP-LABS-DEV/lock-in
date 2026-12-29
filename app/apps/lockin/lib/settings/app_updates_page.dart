import 'dart:async';
import 'dart:io' as io;

import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:lockin_ui/lockin_ui.dart';

import '../data/providers.dart';
import '../link/browser_offer.dart';
import '../updates/update_controller.dart';
import '../updates/update_models.dart';
import 'settings_page.dart';

const lockinSourceCodeUrl = 'https://github.com/POP-LABS-DEV/lock-in';

class AppUpdatesPage extends ConsumerStatefulWidget {
  const AppUpdatesPage({super.key});

  @override
  ConsumerState<AppUpdatesPage> createState() => _AppUpdatesPageState();
}

class _AppUpdatesPageState extends ConsumerState<AppUpdatesPage> {
  @override
  void initState() {
    super.initState();
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (!mounted) return;
      unawaited(ref.read(updateControllerProvider.notifier).refreshLocalInfo());
    });
  }

  @override
  Widget build(BuildContext context) {
    final state = ref.watch(updateControllerProvider);
    final notifier = ref.read(updateControllerProvider.notifier);
    final available = state.available;
    final asset = available?.manifest.assetForPlatform(state.platform);
    return AppUpdatesScreen(
      onBack: () => settingsBack(context),
      phase: _mapPhase(state.phase),
      currentVersion: state.currentVersion.isEmpty
          ? '2.0.0'
          : state.currentVersion,
      currentVersionCode: state.currentVersionCode,
      platformLabel: switch (state.platform) {
        'android' => 'Android',
        'linux_arch' => 'Arch Linux (x86_64)',
        _ => state.platform.isEmpty ? 'Unknown' : state.platform,
      },
      silentInstallSupported: state.silentInstallSupported,
      protectAppOverwrite: state.protectAppOverwrite,
      canSelfUpdate: state.canSelfUpdate,
      unavailableReason: state.unavailableReason,
      availableVersion: available?.manifest.version,
      availableSizeLabel: asset == null ? null : _formatBytes(asset.size),
      releaseNotes: available?.manifest.notes,
      downloadProgress: state.downloadProgress,
      installProgress: state.installProgress,
      progressDetail: state.progressDetail,
      message: state.message,
      onCheck: () => unawaited(notifier.checkNow()),
      onInstall: () => unawaited(notifier.downloadAndInstall()),
      onOpenDeviceProtection: () => context.push('/settings/device'),
      autoCheckEnabled: state.autoCheckEnabled,
      onAutoCheckChanged: (enabled) =>
          unawaited(notifier.setAutoCheckEnabled(enabled)),
      onOpenSourceCode: () => unawaited(_openSourceCode()),
    );
  }

  Future<void> _openSourceCode() async {
    final link = ref.read(linkRepoProvider);
    if (io.Platform.isLinux) {
      await link.open('', lockinSourceCodeUrl, privateTab: false);
      return;
    }
    final installed = await ref.read(deviceRepoProvider).installedApps();
    final browsers = await offeredBrowsers(
      allowed: const [],
      installed: installed,
    );
    final appId = browsers.isEmpty ? '' : browsers.first.appId;
    await link.open(appId, lockinSourceCodeUrl, privateTab: false);
  }

  AppUpdateViewPhase _mapPhase(UpdatePhase phase) => switch (phase) {
    UpdatePhase.idle => AppUpdateViewPhase.idle,
    UpdatePhase.unconfigured => AppUpdateViewPhase.unconfigured,
    UpdatePhase.checking => AppUpdateViewPhase.checking,
    UpdatePhase.upToDate => AppUpdateViewPhase.upToDate,
    UpdatePhase.available => AppUpdateViewPhase.available,
    UpdatePhase.downloading => AppUpdateViewPhase.downloading,
    UpdatePhase.verifying => AppUpdateViewPhase.verifying,
    UpdatePhase.installing => AppUpdateViewPhase.installing,
    UpdatePhase.installed => AppUpdateViewPhase.installed,
    UpdatePhase.blockedOverwrite => AppUpdateViewPhase.blockedOverwrite,
    UpdatePhase.permissionRequired => AppUpdateViewPhase.permissionRequired,
    UpdatePhase.error => AppUpdateViewPhase.error,
  };

  String _formatBytes(int bytes) {
    if (bytes >= 1024 * 1024) {
      return '${(bytes / (1024 * 1024)).toStringAsFixed(1)} MB';
    }
    if (bytes >= 1024) {
      return '${(bytes / 1024).toStringAsFixed(0)} KB';
    }
    return '$bytes B';
  }
}
