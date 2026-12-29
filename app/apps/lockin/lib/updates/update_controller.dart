import 'dart:async';
import 'dart:io';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:path_provider/path_provider.dart';

import '../data/host_events.dart';
import '../data/providers.dart';
import 'github_release_client.dart';
import 'update_config.dart';
import 'update_models.dart';

final updateConfigProvider = Provider<UpdateConfig>(
  (ref) => UpdateConfig.fromEnvironment,
);

final releaseClientProvider = Provider<GitHubReleaseClient>(
  (ref) => GitHubReleaseClient(config: ref.watch(updateConfigProvider)),
);

final updateDownloadDirProvider = Provider<Future<Directory> Function()>(
  (ref) => getTemporaryDirectory,
);

final updateControllerProvider =
    NotifierProvider<UpdateController, UpdateState>(UpdateController.new);

class UpdateController extends Notifier<UpdateState> {
  static const Duration _initialDelay = Duration(seconds: 5);
  static const Duration _pollInterval = Duration(hours: 6);

  Timer? _initialTimer;
  Timer? _periodicTimer;
  StreamSubscription<UpdateProgressEvent>? _progressSub;
  bool _autoStarted = false;
  bool _busy = false;
  int _autoEpoch = 0;

  @override
  UpdateState build() {
    _progressSub?.cancel();
    _progressSub = updateProgressEvents.stream.listen(_onNativeProgress);
    ref.onDispose(() {
      _initialTimer?.cancel();
      _periodicTimer?.cancel();
      _progressSub?.cancel();
    });
    final cfg = ref.watch(updateConfigProvider);
    return UpdateState(
      phase: cfg.isConfigured ? UpdatePhase.idle : UpdatePhase.unconfigured,
      currentVersion: cfg.compiledVersion,
      currentVersionCode: cfg.compiledBuild,
    );
  }

  void _onNativeProgress(UpdateProgressEvent event) {
    if (!_busy || !ref.mounted) return;
    final ratio = event.progress >= 0 ? event.progress.clamp(0.0, 1.0) : null;
    final version = state.available?.manifest.version ?? '';
    switch (event.stage) {
      case 'verifying':
        state = state.copyWith(
          phase: UpdatePhase.verifying,
          installProgress: ratio,
          clearInstallProgress: ratio == null,
          progressDetail: event.message.isNotEmpty
              ? event.message
              : 'Verifying signature and checksum...',
        );
      case 'staging':
        final pct = ratio == null ? '' : ' · ${(ratio * 100).round()}%';
        state = state.copyWith(
          phase: UpdatePhase.installing,
          installProgress: ratio,
          clearInstallProgress: ratio == null,
          message: version.isNotEmpty
              ? 'Preparing Lock-In v$version...'
              : 'Preparing installer...',
          progressDetail: 'Preparing installer$pct',
        );
      case 'awaiting_confirmation':
        state = state.copyWith(
          phase: UpdatePhase.installing,
          clearInstallProgress: true,
          message: event.message.isNotEmpty
              ? event.message
              : 'Confirm the update prompt to finish installing.',
          progressDetail: 'Waiting for Android confirmation...',
        );
      case 'installing':
        final pct = ratio == null ? '' : ' · ${(ratio * 100).round()}%';
        state = state.copyWith(
          phase: UpdatePhase.installing,
          installProgress: ratio,
          clearInstallProgress: ratio == null,
          message: version.isNotEmpty
              ? 'Installing Lock-In v$version...'
              : 'Installing update...',
          progressDetail: ratio != null
              ? 'Installing update$pct'
              : (event.message.isNotEmpty
                    ? event.message
                    : 'Installing update...'),
        );
    }
  }

  /// Starts a check after launch and every 6 hours while open.
  ///
  /// Skips both timers when [LockinSettings.disableAutoUpdateChecks] is set.
  Future<void> startAutoCheck() async {
    if (_autoStarted) return;
    _autoStarted = true;
    final epoch = ++_autoEpoch;
    final cfg = ref.read(updateConfigProvider);
    final enabled = await _readAutoCheckEnabled();
    if (!ref.mounted || epoch != _autoEpoch) return;
    state = state.copyWith(autoCheckEnabled: enabled);
    if (!cfg.isConfigured || !enabled) return;
    _armAutoTimers();
  }

  /// Persists automatic checks and starts or cancels the background timers.
  ///
  /// Manual [checkNow] keeps working when [enabled] is false.
  Future<void> setAutoCheckEnabled(bool enabled) async {
    final epoch = ++_autoEpoch;
    final saved = await _writeAutoCheckEnabled(enabled);
    if (!ref.mounted || epoch != _autoEpoch || !saved) return;
    state = state.copyWith(autoCheckEnabled: enabled);
    final cfg = ref.read(updateConfigProvider);
    if (!enabled || !cfg.isConfigured) {
      _cancelAutoTimers();
      return;
    }
    _autoStarted = true;
    _armAutoTimers();
  }

  void _armAutoTimers() {
    _cancelAutoTimers();
    _initialTimer = Timer(_initialDelay, () {
      unawaited(checkNow(silent: true));
    });
    _periodicTimer = Timer.periodic(_pollInterval, (_) {
      unawaited(checkNow(silent: true));
    });
  }

  void _cancelAutoTimers() {
    _initialTimer?.cancel();
    _initialTimer = null;
    _periodicTimer?.cancel();
    _periodicTimer = null;
  }

  Future<bool> _readAutoCheckEnabled() async {
    try {
      final bytes = await ref.read(policyRepoProvider).readBundle();
      if (bytes.isEmpty) return true;
      final bundle = PolicyBundle.fromBuffer(bytes);
      if (!bundle.hasSettings()) return true;
      return !bundle.settings.disableAutoUpdateChecks;
    } catch (_) {
      return true;
    }
  }

  Future<bool> _writeAutoCheckEnabled(bool enabled) async {
    try {
      final bytes = await ref.read(policyRepoProvider).readBundle();
      final bundle = bytes.isEmpty
          ? PolicyBundle()
          : PolicyBundle.fromBuffer(bytes);
      final settings = bundle.hasSettings()
          ? bundle.settings.deepCopy()
          : LockinSettings();
      settings.disableAutoUpdateChecks = !enabled;
      final result = await ref
          .read(policyRepoProvider)
          .applySettings(settings.writeToBuffer());
      return result.ok;
    } catch (_) {
      return false;
    }
  }

  void dismissBanner() {
    final ver = state.available?.manifest.version;
    if (ver == null) return;
    state = state.copyWith(bannerDismissedForVersion: ver);
  }

  /// Refreshes installed version & overwrite-protection state without hitting GitHub.
  Future<void> refreshLocalInfo() async {
    final autoCheck = await _readAutoCheckEnabled();
    if (!ref.mounted) return;
    try {
      final info = await ref.read(deviceRepoProvider).appVersionInfo();
      if (!ref.mounted) return;
      final cfg = ref.read(updateConfigProvider);
      state = state.copyWith(
        currentVersion: info.versionName.isNotEmpty
            ? info.versionName
            : cfg.compiledVersion,
        currentVersionCode: info.versionCode > 0
            ? info.versionCode
            : cfg.compiledBuild,
        platform: info.platform,
        canSelfUpdate: info.canSelfUpdate,
        silentInstallSupported: info.silentInstallSupported,
        protectAppOverwrite: info.protectAppOverwrite,
        unavailableReason: info.unavailableReason,
        autoCheckEnabled: autoCheck,
      );
    } catch (_) {
      if (!ref.mounted) return;
      state = state.copyWith(autoCheckEnabled: autoCheck);
    }
  }

  Future<void> checkNow({bool silent = false}) async {
    if (_busy) return;
    final cfg = ref.read(updateConfigProvider);
    await refreshLocalInfo();
    if (!cfg.isConfigured) {
      if (!silent) {
        state = state.copyWith(
          phase: UpdatePhase.unconfigured,
          message: 'Updates are not configured in this build. Release builds embed the private update feed token.',
        );
      }
      return;
    }

    _busy = true;
    if (!silent) {
      state = state.copyWith(
        phase: UpdatePhase.checking,
        clearMessage: true,
        clearProgress: true,
      );
    }
    try {
      final fetched = await ref
          .read(releaseClientProvider)
          .fetchLatest(currentVersion: state.currentVersion);
      final asset = fetched.manifest.assetForPlatform(state.platform);
      final now = DateTime.now();

      final isNewer = _isNewerThanInstalled(
        remoteVersion: fetched.manifest.version,
        remoteVersionCode: fetched.manifest.versionCode,
        localVersion: state.currentVersion,
        localVersionCode: state.currentVersionCode,
        platform: state.platform,
      );

      if (isNewer && asset != null) {
        state = state.copyWith(
          phase: state.protectAppOverwrite
              ? UpdatePhase.blockedOverwrite
              : UpdatePhase.available,
          available: fetched,
          lastCheckedAt: now,
          clearProgress: true,
          message: state.protectAppOverwrite
              ? 'Update v${fetched.manifest.version} is ready, but Protect App From Overwrite is ON.'
              : null,
          clearMessage: !state.protectAppOverwrite,
        );
      } else {
        state = state.copyWith(
          phase: UpdatePhase.upToDate,
          clearAvailable: true,
          lastCheckedAt: now,
          clearProgress: true,
          clearMessage: true,
        );
      }
    } catch (error) {
      if (!silent) {
        state = state.copyWith(
          phase: UpdatePhase.error,
          message: error.toString(),
          clearProgress: true,
        );
      }
    } finally {
      _busy = false;
    }
  }

  Future<void> downloadAndInstall() async {
    if (_busy) return;
    final fetched = state.available;
    if (fetched == null) {
      await checkNow();
      return;
    }

    await refreshLocalInfo();
    if (state.protectAppOverwrite) {
      state = state.copyWith(
        phase: UpdatePhase.blockedOverwrite,
        message: 'Protect App From Overwrite is ON. Turn it off in Device Protection before installing updates.',
      );
      return;
    }
    if (!state.canSelfUpdate) {
      state = state.copyWith(
        phase: UpdatePhase.error,
        message: state.unavailableReason.isNotEmpty
            ? state.unavailableReason
            : 'Self-update is not available on this installation.',
      );
      return;
    }

    final asset = fetched.manifest.assetForPlatform(state.platform);
    final assetUrl = asset == null
        ? null
        : fetched.assetDownloadUrls[asset.name];
    if (asset == null || assetUrl == null) {
      state = state.copyWith(
        phase: UpdatePhase.error,
        message: 'No release binary is available for ${state.platform}.',
      );
      return;
    }

    _busy = true;
    state = state.copyWith(
      phase: UpdatePhase.downloading,
      downloadProgress: 0.0,
      clearInstallProgress: true,
      progressDetail: asset.size > 0
          ? '0 B of ${_formatBytes(asset.size)}'
          : 'Starting download...',
      message: 'Downloading ${asset.name}...',
    );

    try {
      if (!isSafeReleaseAssetName(asset.name)) {
        state = state.copyWith(
          phase: UpdatePhase.error,
          message: 'Release asset name is not a safe file name.',
        );
        return;
      }
      final tmpDir = await ref.read(updateDownloadDirProvider)();
      final updatesDir = Directory('${tmpDir.path}/lockin-updates');
      final dest = File('${updatesDir.path}/${asset.name}');
      final destPath = dest.absolute.path;
      final rootPath = updatesDir.absolute.path;
      if (destPath != rootPath && !destPath.startsWith('$rootPath/')) {
        state = state.copyWith(
          phase: UpdatePhase.error,
          message: 'Release asset path escaped the updates directory.',
        );
        return;
      }
      final downloaded = await ref
          .read(releaseClientProvider)
          .downloadVerifiedAsset(
            assetUrl: assetUrl,
            destination: dest,
            expectedSha256: asset.sha256,
            expectedSize: asset.size,
            currentVersion: state.currentVersion,
            onProgress: (p) {
              if (!ref.mounted) return;
              state = state.copyWith(
                phase: UpdatePhase.downloading,
                downloadProgress: p,
              );
            },
            onBytesProgress: (received, total) {
              if (!ref.mounted) return;
              state = state.copyWith(
                phase: UpdatePhase.downloading,
                downloadProgress: total > 0
                    ? (received / total).clamp(0.0, 1.0)
                    : null,
                progressDetail: total > 0
                    ? '${_formatBytes(received)} of ${_formatBytes(total)}'
                    : '${_formatBytes(received)} downloaded',
              );
            },
            onVerifying: () {
              if (!ref.mounted) return;
              state = state.copyWith(
                phase: UpdatePhase.verifying,
                downloadProgress: 1.0,
                clearInstallProgress: true,
                message: 'Verifying v${fetched.manifest.version}...',
                progressDetail: 'Checking SHA-256 integrity...',
              );
            },
          );

      state = state.copyWith(
        phase: UpdatePhase.installing,
        downloadProgress: 1.0,
        clearInstallProgress: true,
        message:
            'Verifying signature and installing v${fetched.manifest.version}...',
        progressDetail: 'Preparing installer...',
      );

      final result = await ref
          .read(deviceRepoProvider)
          .installAppUpdate(
            downloaded.path,
            fetched.manifestJson,
            fetched.manifestSigHex,
          );

      switch (result.status) {
        case 'installed' || 'started':
          state = state.copyWith(
            phase: UpdatePhase.installed,
            message: result.message,
            clearProgress: true,
          );
        case 'cancelled':
          state = state.copyWith(
            phase: UpdatePhase.available,
            message: result.message.isNotEmpty
                ? result.message
                : 'Update installation was cancelled.',
            clearProgress: true,
          );
        case 'pending_user_action':
          // Never leave buttons permanently locked if a platform returns early.
          state = state.copyWith(
            phase: UpdatePhase.available,
            message: result.message.isNotEmpty ? result.message : 'Confirm the update prompt to finish installing, or tap Install to retry.',
            clearProgress: true,
          );
        case 'blocked_overwrite':
          state = state.copyWith(
            phase: UpdatePhase.blockedOverwrite,
            protectAppOverwrite: true,
            message: result.message,
            clearProgress: true,
          );
        case 'permission_required':
          state = state.copyWith(
            phase: UpdatePhase.permissionRequired,
            message: result.message,
            clearProgress: true,
          );
        default:
          state = state.copyWith(
            phase: UpdatePhase.error,
            message: result.message.isNotEmpty
                ? result.message
                : 'Update installation failed.',
            clearProgress: true,
          );
      }
    } catch (error) {
      state = state.copyWith(
        phase: UpdatePhase.error,
        message: error.toString(),
        clearProgress: true,
      );
    } finally {
      _busy = false;
    }
  }

  static bool _isNewerThanInstalled({
    required String remoteVersion,
    required int remoteVersionCode,
    required String localVersion,
    required int localVersionCode,
    required String platform,
  }) {
    final cmp = compareSemver(remoteVersion, localVersion);
    if (platform == 'android' && localVersionCode > 0) {
      if (remoteVersionCode <= localVersionCode) return false;
      return cmp == null ? true : cmp >= 0;
    }
    return cmp != null && cmp > 0;
  }

  static String _formatBytes(int bytes) {
    if (bytes >= 1024 * 1024) {
      return '${(bytes / (1024 * 1024)).toStringAsFixed(1)} MB';
    }
    if (bytes >= 1024) {
      return '${(bytes / 1024).toStringAsFixed(0)} KB';
    }
    return '$bytes B';
  }
}
