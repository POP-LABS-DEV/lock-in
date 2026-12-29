import 'dart:typed_data';

import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:lockin_enforcer/lockin_enforcer.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

import '../buddy/buddy_provider.dart';
import '../buddy/session.dart';
import '../data/providers.dart';
import '../relay/devices.dart';
import 'decode.dart';
import 'installed.dart';

/// Badge for an Android app in the target picker.
const phoneAppMark = 'Phone';

/// Badge for a Linux app in the target picker.
const desktopAppMark = 'Desktop';

/// Cached installed apps from linked devices, including this one.
Future<({String selfDeviceId, SyncedDeviceApps apps})> loadSyncedDeviceApps(
  WidgetRef ref,
) async {
  try {
    if (isDesktopHost) {
      final status = await DesktopDaemonClient.instance.getSyncStatus();
      final apps = await DesktopDaemonClient.instance.getSyncedDeviceApps();
      try {
        final profile = await DesktopDaemonClient.instance.getAccountProfile();
        applySyncedDeviceLabels(apps, profile);
      } catch (_) {}
      return (selfDeviceId: status.deviceId, apps: apps);
    }
    final session = ref.read(buddySessionProvider);
    if (session is BuddySession) {
      final apps = await session.syncedDeviceApps();
      try {
        applySyncedDeviceLabels(apps, await session.cachedProfile());
      } catch (_) {}
      return (selfDeviceId: session.phone.session.deviceId, apps: apps);
    }
  } catch (_) {}
  return (selfDeviceId: '', apps: SyncedDeviceApps());
}

/// Local apps plus apps installed on linked devices, each marked Phone or Desktop.
///
/// The same app id is listed once. This device's own inventory is the local
/// list, so a second copy from sync is not added.
List<RuleTarget> blockableApps({
  required List<RuleTarget> local,
  required SyncedDeviceApps synced,
  required String selfDeviceId,
  required bool linuxDesktop,
}) {
  final localPlatform = linuxDesktop
      ? Platform.PLATFORM_LINUX
      : Platform.PLATFORM_ANDROID;
  final counts = <Platform, int>{};
  var selfName = '';
  final selfKnown =
      selfDeviceId.isNotEmpty && synced.byDevice.containsKey(selfDeviceId);
  for (final inv in synced.byDevice.values) {
    counts[inv.platform] = (counts[inv.platform] ?? 0) + 1;
    if (inv.deviceId == selfDeviceId) selfName = inv.displayName;
  }
  if (!selfKnown) {
    counts[localPlatform] = (counts[localPlatform] ?? 0) + 1;
  }
  final localBadge = _mark(
    localPlatform,
    selfName,
    shared: (counts[localPlatform] ?? 0) > 1,
    local: true,
    linuxDesktop: linuxDesktop,
  );
  final seen = <String>{};
  final apps = <RuleTarget>[
    for (final app in local)
      if (app.id.isNotEmpty && seen.add(app.id)) _withBadge(app, localBadge),
  ];
  final remote = <RuleTarget>[];
  final remoteAt = <String, int>{};
  // Newest inventory wins. An older copy of the same app can still fill an
  // icon the newest publish left empty. Device id order must not matter:
  // a stale slot sorts first and used to hide the icons on the current one.
  final deviceIds = synced.byDevice.keys.toList()
    ..sort((a, b) {
      final byTime = _updatedAt(synced.byDevice[b])
          .compareTo(_updatedAt(synced.byDevice[a]));
      if (byTime != 0) return byTime;
      return a.compareTo(b);
    });
  for (final devId in deviceIds) {
    if (devId.isEmpty || devId == selfDeviceId) continue;
    final inv = synced.byDevice[devId];
    if (inv == null) continue;
    final badge = _mark(
      inv.platform,
      inv.displayName,
      shared: (counts[inv.platform] ?? 0) > 1,
      local: false,
      linuxDesktop: linuxDesktop,
    );
    final fallback = switch (inv.platform) {
      Platform.PLATFORM_LINUX => Icons.computer_rounded,
      Platform.PLATFORM_ANDROID => Icons.smartphone_rounded,
      _ => Icons.apps_outlined,
    };
    for (final entry in inv.apps) {
      if (entry.appId.isEmpty || seen.contains(entry.appId)) continue;
      final image = entry.icon.isEmpty ? null : Uint8List.fromList(entry.icon);
      final at = remoteAt[entry.appId];
      if (at != null) {
        if (remote[at].image == null && image != null) {
          remote[at] = remote[at].withImage(image);
        }
        continue;
      }
      remoteAt[entry.appId] = remote.length;
      remote.add(
        RuleTarget(
          name: entry.label.isEmpty ? entry.appId : entry.label,
          package: entry.appId,
          detail: entry.appId,
          badge: badge,
          icon: fallback,
          image: image,
        ),
      );
    }
  }
  remote.sort((a, b) {
    final byBadge = a.badge.toLowerCase().compareTo(b.badge.toLowerCase());
    if (byBadge != 0) return byBadge;
    return a.name.toLowerCase().compareTo(b.name.toLowerCase());
  });
  return [...apps, ...remote];
}

/// Installed apps on this device, with Phone or Desktop badges and linked icons.
Future<List<RuleTarget>> loadBlockableApps(WidgetRef ref) async {
  final bytes = await ref.read(deviceRepoProvider).installedApps();
  final synced = await loadSyncedDeviceApps(ref);
  return blockableApps(
    local: [for (final app in decodeApps(bytes).apps) installedTarget(app)],
    synced: synced.apps,
    selfDeviceId: synced.selfDeviceId,
    linuxDesktop: isDesktopHost,
  );
}

/// Launcher icons and labels, with this device and newest synced inventories winning.
Future<({Map<String, Uint8List> icons, Map<String, String> labels})>
loadAppFaces(WidgetRef ref) async {
  final icons = <String, Uint8List>{};
  final labels = <String, String>{};
  try {
    final installed = decodeApps(
      await ref.read(deviceRepoProvider).installedApps(),
    );
    for (final app in installed.apps) {
      if (app.packageName.isEmpty) continue;
      if (app.icon.isNotEmpty) {
        icons[app.packageName] = Uint8List.fromList(app.icon);
      }
      if (app.label.isNotEmpty) labels[app.packageName] = app.label;
    }
  } catch (_) {}
  final synced = await loadSyncedDeviceApps(ref);
  final deviceIds = synced.apps.byDevice.keys.toList()
    ..sort((a, b) {
      final byTime = _updatedAt(synced.apps.byDevice[b])
          .compareTo(_updatedAt(synced.apps.byDevice[a]));
      if (byTime != 0) return byTime;
      return a.compareTo(b);
    });
  for (final devId in deviceIds) {
    final inv = synced.apps.byDevice[devId];
    if (inv == null) continue;
    for (final app in inv.apps) {
      if (app.appId.isEmpty) continue;
      if (app.icon.isNotEmpty) {
        icons.putIfAbsent(app.appId, () => Uint8List.fromList(app.icon));
      }
      if (app.label.isNotEmpty) {
        labels.putIfAbsent(app.appId, () => app.label);
      }
    }
  }
  return (icons: icons, labels: labels);
}

const _genericSegments = <String>{
  'com',
  'org',
  'net',
  'io',
  'app',
  'dev',
  'me',
  'co',
  'android',
  'desktop',
  'linux',
  'client',
  'gui',
  'bin',
};

String _stripDesktopSuffix(String raw) {
  final trimmed = raw.trim();
  if (trimmed.toLowerCase().endsWith('.desktop')) {
    return trimmed.substring(0, trimmed.length - 8);
  }
  return trimmed;
}

Iterable<String> _idAliases(String id) {
  final norm = _stripDesktopSuffix(id).toLowerCase();
  if (norm.isEmpty) return const [];
  final out = <String>{norm, norm.replaceAll('_', '-')};
  final parts = norm
      .split('.')
      .where((p) => p.length >= 3 && !_genericSegments.contains(p))
      .toList();
  for (final part in parts) {
    out.add(part);
    out.add(part.replaceAll('_', '-'));
  }
  return out;
}

const _domainToAppAliases = <String, List<String>>{
  'x.com': ['twitter', 'com.twitter.android'],
  'twitter.com': ['twitter', 'com.twitter.android'],
  'youtu.be': ['youtube', 'com.google.android.youtube'],
  'youtube.com': ['youtube', 'com.google.android.youtube'],
  'instagram.com': ['instagram', 'com.instagram.android'],
  'reddit.com': ['reddit', 'com.reddit.frontpage'],
  'discord.com': ['discord', 'com.discord'],
  'discord.gg': ['discord', 'com.discord'],
  'twitch.tv': ['twitch', 'tv.twitch.android.app'],
  'tiktok.com': ['tiktok', 'com.zhiliaoapp.musically'],
  'facebook.com': ['facebook', 'com.facebook.katana'],
  'whatsapp.com': ['whatsapp', 'com.whatsapp'],
  'web.whatsapp.com': ['whatsapp', 'com.whatsapp'],
  'spotify.com': ['spotify', 'com.spotify.music'],
  'netflix.com': ['netflix', 'com.netflix.mediaclient'],
  'pinterest.com': ['pinterest', 'com.pinterest'],
  'snapchat.com': ['snapchat', 'com.snapchat.android'],
  'steampowered.com': ['steam'],
  'store.steampowered.com': ['steam'],
};

/// Resolves an app icon from [icons], tolerating case, `.desktop` suffixes,
/// popular domain-to-app aliases, and unambiguous Flatpak / reverse-DNS segment differences.
Uint8List? lookupAppIcon(Map<String, Uint8List> icons, String key) {
  if (key.isEmpty || icons.isEmpty) return null;
  final direct = icons[key];
  if (direct != null && direct.isNotEmpty) return direct;
  final lower = _stripDesktopSuffix(key).toLowerCase();
  for (final entry in icons.entries) {
    if (_stripDesktopSuffix(entry.key).toLowerCase() == lower &&
        entry.value.isNotEmpty) {
      return entry.value;
    }
  }
  final host = normalizeWebsiteHost(key);
  if (host != null) {
    final mapped = _domainToAppAliases[host];
    if (mapped != null) {
      for (final alias in mapped) {
        final hit = _lookupAlias(icons, alias);
        if (hit != null) return hit;
      }
    }
  }
  final wanted = _idAliases(host ?? key).toSet();
  if (wanted.isEmpty) return null;
  return _lookupWantedAliases(icons, wanted);
}

Uint8List? _lookupAlias(Map<String, Uint8List> icons, String alias) {
  final direct = icons[alias];
  if (direct != null && direct.isNotEmpty) return direct;
  return _lookupWantedAliases(icons, _idAliases(alias).toSet());
}

Uint8List? _lookupWantedAliases(
  Map<String, Uint8List> icons,
  Set<String> wanted,
) {
  Uint8List? candidate;
  for (final entry in icons.entries) {
    if (entry.value.isEmpty) continue;
    final entryAliases = _idAliases(entry.key);
    if (entryAliases.any(wanted.contains)) {
      if (candidate != null) {
        // Prefer shortest exact non-ambiguous match; skip if ambiguous across distinct icons.
        return null;
      }
      candidate = entry.value;
    }
  }
  return candidate;
}

int _updatedAt(DeviceAppInventory? inventory) {
  final stamp = inventory?.updatedAtUnixMs;
  if (stamp == null) return 0;
  return stamp.toInt();
}

String _mark(
  Platform platform,
  String displayName, {
  required bool shared,
  required bool local,
  required bool linuxDesktop,
}) {
  final base = switch (platform) {
    Platform.PLATFORM_LINUX => desktopAppMark,
    Platform.PLATFORM_ANDROID => phoneAppMark,
    _ => '',
  };
  if (base.isEmpty || !shared) return base;
  final name = displayName.trim();
  if (name.isEmpty) {
    if (!local) return base;
    return '$base · ${linuxDesktop ? 'This desktop' : 'This phone'}';
  }
  return '$base · $name';
}

RuleTarget _withBadge(RuleTarget app, String badge) {
  return RuleTarget(
    name: app.name,
    package: app.package,
    detail: app.detail,
    badge: badge,
    icon: app.icon,
    image: app.image,
    kind: app.kind,
    extensionId: app.extensionId,
  );
}
