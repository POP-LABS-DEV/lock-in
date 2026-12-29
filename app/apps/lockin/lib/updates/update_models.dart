import 'dart:convert';

final _releaseAssetName = RegExp(r'^[A-Za-z0-9._-]+$');

/// True when [name] is a single path segment with no traversal.
bool isSafeReleaseAssetName(String name) {
  if (name.isEmpty || name.contains('..')) return false;
  if (name.contains('/') || name.contains('\\')) return false;
  return _releaseAssetName.hasMatch(name);
}

class ReleaseAsset {
  const ReleaseAsset({
    required this.name,
    required this.sha256,
    required this.size,
  });

  final String name;
  final String sha256;
  final int size;

  static ReleaseAsset? fromJson(Object? raw) {
    if (raw is! Map<String, Object?>) return null;
    final name = raw['name'];
    final sha = raw['sha256'];
    final size = raw['size'];
    if (name is! String ||
        sha is! String ||
        sha.trim().length != 64 ||
        size is! int ||
        size <= 0) {
      return null;
    }
    final trimmed = name.trim();
    if (!isSafeReleaseAssetName(trimmed)) return null;
    return ReleaseAsset(
      name: trimmed,
      sha256: sha.trim().toLowerCase(),
      size: size,
    );
  }
}

class ReleaseManifest {
  const ReleaseManifest({
    required this.version,
    required this.versionCode,
    required this.tag,
    required this.publishedAt,
    required this.notes,
    required this.androidApk,
    required this.wearApk,
    required this.linuxArch,
  });

  final String version;
  final int versionCode;
  final String tag;
  final String publishedAt;
  final String notes;
  final ReleaseAsset? androidApk;
  final ReleaseAsset? wearApk;
  final ReleaseAsset? linuxArch;

  ReleaseAsset? assetForPlatform(String platform) => switch (platform) {
    'android' => androidApk,
    'linux_arch' => linuxArch,
    _ => null,
  };

  static ReleaseManifest? parse(String rawJson) {
    try {
      final decoded = jsonDecode(rawJson);
      if (decoded is! Map<String, Object?>) return null;
      final version = decoded['version'];
      final versionCode = decoded['versionCode'];
      final assets = decoded['assets'];
      if (version is! String ||
          version.trim().isEmpty ||
          versionCode is! int ||
          versionCode <= 0 ||
          assets is! Map<String, Object?>) {
        return null;
      }
      return ReleaseManifest(
        version: version.trim(),
        versionCode: versionCode,
        tag: (decoded['tag'] as String?)?.trim() ?? 'v${version.trim()}',
        publishedAt: (decoded['publishedAt'] as String?)?.trim() ?? '',
        notes: (decoded['notes'] as String?)?.trim() ?? '',
        androidApk: ReleaseAsset.fromJson(assets['android_apk']),
        wearApk: ReleaseAsset.fromJson(assets['wear_apk']),
        linuxArch: ReleaseAsset.fromJson(assets['linux_arch_x86_64']),
      );
    } catch (_) {
      return null;
    }
  }
}

class FetchedRelease {
  const FetchedRelease({
    required this.manifest,
    required this.manifestJson,
    required this.manifestSigHex,
    required this.assetDownloadUrls,
  });

  final ReleaseManifest manifest;
  final String manifestJson;
  final String manifestSigHex;

  /// Maps asset file name (e.g. `lockin-android-2.0.1.apk`) -> GitHub API asset URL.
  final Map<String, Uri> assetDownloadUrls;
}

enum UpdatePhase {
  idle,
  unconfigured,
  checking,
  upToDate,
  available,
  downloading,
  verifying,
  installing,
  installed,
  blockedOverwrite,
  permissionRequired,
  error,
}

class UpdateState {
  const UpdateState({
    this.phase = UpdatePhase.idle,
    this.currentVersion = '',
    this.currentVersionCode = 0,
    this.platform = '',
    this.canSelfUpdate = true,
    this.silentInstallSupported = false,
    this.protectAppOverwrite = false,
    this.unavailableReason = '',
    this.available,
    this.downloadProgress,
    this.installProgress,
    this.progressDetail,
    this.message,
    this.lastCheckedAt,
    this.bannerDismissedForVersion,
    this.autoCheckEnabled = true,
  });

  final UpdatePhase phase;
  final String currentVersion;
  final int currentVersionCode;
  final String platform;
  final bool canSelfUpdate;
  final bool silentInstallSupported;
  final bool protectAppOverwrite;
  final String unavailableReason;
  final FetchedRelease? available;
  final double? downloadProgress;
  final double? installProgress;
  final String? progressDetail;
  final String? message;
  final DateTime? lastCheckedAt;
  final String? bannerDismissedForVersion;

  /// When false, launch and 6-hour checks stay off. Manual checks still run.
  final bool autoCheckEnabled;

  bool get hasUpdate => available != null;

  bool get showBanner =>
      available != null &&
      bannerDismissedForVersion != available!.manifest.version &&
      phase != UpdatePhase.installed;

  UpdateState copyWith({
    UpdatePhase? phase,
    String? currentVersion,
    int? currentVersionCode,
    String? platform,
    bool? canSelfUpdate,
    bool? silentInstallSupported,
    bool? protectAppOverwrite,
    String? unavailableReason,
    FetchedRelease? available,
    bool clearAvailable = false,
    double? downloadProgress,
    double? installProgress,
    bool clearInstallProgress = false,
    String? progressDetail,
    bool clearProgress = false,
    String? message,
    bool clearMessage = false,
    DateTime? lastCheckedAt,
    String? bannerDismissedForVersion,
    bool? autoCheckEnabled,
  }) {
    return UpdateState(
      phase: phase ?? this.phase,
      currentVersion: currentVersion ?? this.currentVersion,
      currentVersionCode: currentVersionCode ?? this.currentVersionCode,
      platform: platform ?? this.platform,
      canSelfUpdate: canSelfUpdate ?? this.canSelfUpdate,
      silentInstallSupported:
          silentInstallSupported ?? this.silentInstallSupported,
      protectAppOverwrite: protectAppOverwrite ?? this.protectAppOverwrite,
      unavailableReason: unavailableReason ?? this.unavailableReason,
      available: clearAvailable ? null : (available ?? this.available),
      downloadProgress: clearProgress
          ? null
          : (downloadProgress ?? this.downloadProgress),
      installProgress: clearProgress || clearInstallProgress
          ? null
          : (installProgress ?? this.installProgress),
      progressDetail: clearProgress
          ? null
          : (progressDetail ?? this.progressDetail),
      message: clearMessage ? null : (message ?? this.message),
      lastCheckedAt: lastCheckedAt ?? this.lastCheckedAt,
      bannerDismissedForVersion:
          bannerDismissedForVersion ?? this.bannerDismissedForVersion,
      autoCheckEnabled: autoCheckEnabled ?? this.autoCheckEnabled,
    );
  }
}

/// Compares two strict `X.Y.Z` semver strings (stripping optional leading `v` and `+build`).
/// Returns negative if `a < b`, 0 if equal, positive if `a > b`, or null if either is malformed.
int? compareSemver(String a, String b) {
  final pa = _parseSemver(a);
  final pb = _parseSemver(b);
  if (pa == null || pb == null) return null;
  for (var i = 0; i < 3; i++) {
    final diff = pa[i] - pb[i];
    if (diff != 0) return diff;
  }
  return 0;
}

List<int>? _parseSemver(String raw) {
  var s = raw.trim();
  if (s.startsWith('v')) s = s.substring(1);
  final plus = s.indexOf('+');
  if (plus >= 0) s = s.substring(0, plus);
  final parts = s.split('.');
  if (parts.length != 3) return null;
  final nums = <int>[];
  for (final p in parts) {
    final n = int.tryParse(p);
    if (n == null || n < 0) return null;
    nums.add(n);
  }
  return nums;
}
