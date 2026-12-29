import 'dart:convert';
import 'dart:io' as io;

import 'package:flutter/services.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

import '../platform/capabilities.dart';

// The asset is a symlink to catalog/browsers.json.
const browserCatalogAsset = 'assets/browsers.json';

/// Installed catalog browsers, in catalog order.
///
/// An empty [allowed] list keeps every installed row. A non-empty list is a filter.
Future<List<LinkBrowserOption>> offeredBrowsers({
  required List<String> allowed,
  required Uint8List installed,
}) async {
  final catalog = await loadBrowserCatalog();
  return browsersFromCatalog(
    catalog: catalog,
    allowed: allowed,
    installed: installedPackageNames(installed),
  );
}

Set<String> installedPackageNames(Uint8List bytes) {
  if (bytes.isEmpty) return const {};
  final parsed = InstalledApps.fromBuffer(bytes);
  return {
    for (final app in parsed.apps)
      if (app.packageName.isNotEmpty) app.packageName,
  };
}

List<LinkBrowserOption> browsersFromCatalog({
  required BrowserCatalog catalog,
  required List<String> allowed,
  required Set<String> installed,
  Platform? platform,
}) {
  final activePlatform = platform ?? PlatformCapabilities.relayPlatform;
  final allowedIds = allowed.toSet();
  final offered = <LinkBrowserOption>[];
  final seen = <String>{};
  for (final entry in catalog.entries) {
    if (entry.platform != Platform.PLATFORM_UNSPECIFIED &&
        entry.platform != activePlatform) {
      continue;
    }
    for (final appId in entry.appIds) {
      if (appId.isEmpty) continue;
      if (allowedIds.isNotEmpty && !allowedIds.contains(appId)) continue;
      if (!installed.contains(appId) || !seen.add(appId)) continue;
      offered.add(_option(entry, appId));
    }
  }
  return offered;
}

LinkBrowserOption _option(BrowserEntry entry, String appId) {
  final tab = entry.hasPrivateTab() ? entry.privateTab : null;
  final note = tab == null || tab.notes.isEmpty ? null : tab.notes;
  final name = entry.displayName.isEmpty ? appId : entry.displayName;
  return LinkBrowserOption(
    appId: appId,
    name: name,
    privateFromOtherApps: tab?.acceptedFromOtherApps ?? false,
    privateNote: note,
  );
}

Future<BrowserCatalog> loadBrowserCatalog() async {
  final decoded = jsonDecode(await _catalogText());
  return BrowserCatalog()..mergeFromProto3Json(decoded);
}

/// Android catalog app ids that take the Firefox private-tab extra and full extension install.
Future<Set<String>> firefoxFamilyAppIds() async {
  final catalog = await loadBrowserCatalog();
  return {
    for (final entry in catalog.entries)
      if (entry.platform == Platform.PLATFORM_ANDROID &&
          entry.support == ExtensionSupport.EXTENSION_SUPPORT_FULL &&
          entry.hasPrivateTab() &&
          entry.privateTab.acceptedFromOtherApps &&
          entry.privateTab.booleanExtra == 'private_browsing_mode')
        ...entry.appIds.where((id) => id.isNotEmpty),
  };
}

/// Catalog app ids on the active platform whose browsers cannot load extensions.
Future<Set<String>> unsupportedExtensionAppIds({Platform? platform}) async {
  final catalog = await loadBrowserCatalog();
  return unsupportedExtensionAppIdsFromCatalog(catalog, platform: platform);
}

Set<String> unsupportedExtensionAppIdsFromCatalog(
  BrowserCatalog catalog, {
  Platform? platform,
}) {
  final activePlatform = platform ?? PlatformCapabilities.relayPlatform;
  return {
    for (final entry in catalog.entries)
      if ((entry.platform == Platform.PLATFORM_UNSPECIFIED ||
              entry.platform == activePlatform) &&
          entry.support == ExtensionSupport.EXTENSION_SUPPORT_NONE)
        ...entry.appIds.where((id) => id.isNotEmpty),
  };
}

/// Supported and unsupported browsers for the Lock-In extension on the active platform.
Future<ExtensionBrowserSupportInfo> extensionBrowserSupportInfo({
  Platform? platform,
}) async {
  final catalog = await loadBrowserCatalog();
  return extensionBrowserSupportInfoFromCatalog(catalog, platform: platform);
}

ExtensionBrowserSupportInfo extensionBrowserSupportInfoFromCatalog(
  BrowserCatalog catalog, {
  Platform? platform,
}) {
  final activePlatform = platform ?? PlatformCapabilities.relayPlatform;
  final supported = <String>[];
  final curated = <String>[];
  final unsupported = <String>[];
  final seen = <String>{};

  bool skipEntry(BrowserEntry entry) {
    final id = entry.id.toLowerCase();
    // Hide developer/debug/duplicate/Tor variants from the user-facing list.
    return id.contains('debug') ||
        id.contains('reference') ||
        id.contains('nightly-nightly') ||
        id == 'firefox-nightly-nightly' ||
        id == 'fennec' ||
        id == 'fennec-aurora' ||
        id == 'fennec-dos' ||
        id == 'firefox-focus-beta' ||
        id == 'firefox-focus-nightly' ||
        id == 'firefox-klar' ||
        (activePlatform == Platform.PLATFORM_ANDROID && id.startsWith('tor-'));
  }

  for (final entry in catalog.entries) {
    if (entry.platform != Platform.PLATFORM_UNSPECIFIED &&
        entry.platform != activePlatform) {
      continue;
    }
    if (skipEntry(entry)) continue;
    final name = entry.displayName.trim();
    if (name.isEmpty || !seen.add(name.toLowerCase())) continue;
    switch (entry.support) {
      case ExtensionSupport.EXTENSION_SUPPORT_FULL:
        supported.add(name);
      case ExtensionSupport.EXTENSION_SUPPORT_CURATED:
        curated.add(name);
      case ExtensionSupport.EXTENSION_SUPPORT_NONE:
        unsupported.add(name);
      case ExtensionSupport.EXTENSION_SUPPORT_UNSPECIFIED:
        break;
    }
  }

  final note = switch (activePlatform) {
    Platform.PLATFORM_LINUX =>
      'Firefox, Zen, LibreWolf, Chrome, Chromium, Brave, and more.',
    Platform.PLATFORM_MACOS => 'Safari, Chrome, Firefox, Brave, Arc, and more.',
    Platform.PLATFORM_IOS => 'Safari can load the Lock-In extension. iPhone Chrome and Firefox cannot.',
    _ => 'Firefox, Firefox Nightly, Kiwi, and more. Standard Android Chrome does not support extensions.',
  };
  final unsupportedReason = switch (activePlatform) {
    Platform.PLATFORM_LINUX =>
      'These browsers cannot run the Lock-In extension on Linux.',
    Platform.PLATFORM_MACOS =>
      'These browsers cannot run the Lock-In extension on Mac.',
    Platform.PLATFORM_IOS => 'These browsers cannot load the Lock-In extension on iPhone. Keep "Block browsers without the extension" off if you use them, or switch to Safari.',
    _ => 'These browsers do not support browser extensions on Android. Keep "Block browsers without the extension" off if you use them, or switch to a supported browser.',
  };

  return ExtensionBrowserSupportInfo(
    supported: supported,
    curated: curated,
    unsupported: unsupported,
    note: note,
    unsupportedReason: unsupportedReason,
  );
}

Future<String> _catalogText() async {
  for (final path in const [
    '../../../catalog/browsers.json',
    'catalog/browsers.json',
  ]) {
    final file = io.File(path);
    if (!file.existsSync()) continue;
    return file.readAsStringSync();
  }
  return rootBundle.loadString(browserCatalogAsset);
}
