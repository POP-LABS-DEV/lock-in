import 'dart:async';

import 'package:flutter/material.dart' hide Flow;
import 'package:flutter/services.dart' show PlatformException;
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:lockin_enforcer/lockin_enforcer.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

import '../data/edit_result.dart';
import '../data/providers.dart';
import '../device/facts.dart';
import '../device/linux_device_api.dart';
import '../link/browser_offer.dart';
import '../rules/decode.dart';
import '../rules/edit_outcome.dart';
import 'settings_page.dart';

const _browserExtensionFlowId = 'browser-extension';

class BrowsersLinksPage extends ConsumerStatefulWidget {
  const BrowsersLinksPage({super.key});

  @override
  ConsumerState<BrowsersLinksPage> createState() => _BrowsersLinksPageState();
}

class _BrowsersLinksPageState extends ConsumerState<BrowsersLinksPage> {
  WebConfig _config = WebConfig();
  Flow _extensionFlow = Flow(
    id: _browserExtensionFlowId,
    enabled: false,
    title: 'Browser extension',
  );
  List<LinkBrowserOption> _browsers = const [];
  var _roleHeld = false;
  var _ready = false;
  var _firefoxExtensionMissing = false;
  var _extensionBundled = false;
  String? _fault;
  List<BrowserExtensionStatus> _extensionStatuses = const [];
  List<RememberedBrowser> _remembered = const [];
  Set<String> _firefoxPackages = const {};
  Set<String> _unsupportedPackages = const {};
  ExtensionBrowserSupportInfo? _browserSupportInfo;
  Timer? _statusTimer;

  /// The pigeon client for the two extension-export calls. A test host that has
  /// no engine answers false / throws, which the calls below swallow.
  final _extensionApi = defaultEnforcerApi();

  @override
  void initState() {
    super.initState();
    unawaited(_load());
    _statusTimer = Timer.periodic(const Duration(seconds: 3), (_) {
      if (!_ready) return;
      unawaited(_checkExtension());
    });
  }

  @override
  void dispose() {
    _statusTimer?.cancel();
    super.dispose();
  }

  Future<void> _load() async {
    try {
      final deviceBytes = await ref.read(deviceRepoProvider).state();
      final bundleBytes = await ref.read(policyRepoProvider).readBundle();
      final installed = await ref.read(deviceRepoProvider).installedApps();
      if (!mounted) return;
      final bundle = bundleBytes.isEmpty
          ? PolicyBundle()
          : PolicyBundle.fromBuffer(bundleBytes);
      final config = _webConfig(bundle);
      List<LinkBrowserOption> browsers = const [];
      String? fault = config == null ? 'The web extension is missing.' : null;
      var firefoxPackages = const <String>{};
      var unsupportedPackages = const <String>{};
      ExtensionBrowserSupportInfo? supportInfo;
      try {
        browsers = await offeredBrowsers(
          allowed: const [],
          installed: installed,
        );
        firefoxPackages = await firefoxFamilyAppIds();
        unsupportedPackages = await unsupportedExtensionAppIds();
        supportInfo = await extensionBrowserSupportInfo();
      } catch (_) {
        fault ??= 'Could not read installed browsers.';
      }
      if (!mounted) return;
      final extensionStatuses = await _readExtensionStatuses(
        browsers,
        unsupportedPackages: unsupportedPackages,
      );
      final labels = {
        for (final app in decodeApps(installed).apps)
          app.packageName: app.label.isEmpty ? app.packageName : app.label,
      };
      if (!mounted) return;
      setState(() {
        _roleHeld = decodeDevice(deviceBytes).browserRoleHeld;
        _browsers = browsers;
        _firefoxPackages = firefoxPackages;
        _unsupportedPackages = unsupportedPackages;
        _browserSupportInfo = supportInfo;
        _config = config ?? WebConfig();
        _extensionFlow = _browserExtensionFlow(bundle);
        _fault = fault;
        _ready = true;
        _extensionStatuses = extensionStatuses;
      });
      unawaited(_loadRemembered(labels));
      unawaited(_checkExtension());
      unawaited(_checkBundled());
    } catch (_) {
      if (!mounted) return;
      setState(() {
        _fault = 'Could not read browsers.';
        _ready = true;
      });
    }
  }

  Future<void> _save(WebConfig config) async {
    final result = await ref
        .read(policyRepoProvider)
        .applyWebConfig(config.writeToBuffer());
    if (!mounted) return;
    if (result.challengeId != null) {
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
      setState(() => _fault = result.reason ?? 'Could not save.');
      return;
    }
    setState(() {
      _config = config;
      _fault = null;
    });
  }

  Future<void> _role() async {
    final result = await ref.read(deviceRepoProvider).requestBrowserRole();
    if (!mounted) return;
    if (!result.ok) {
      setState(
        () => _fault = result.reason ?? 'Could not request the browser role.',
      );
      return;
    }
    final bytes = await ref.read(deviceRepoProvider).state();
    if (!mounted) return;
    setState(() => _roleHeld = decodeDevice(bytes).browserRoleHeld);
  }

  @override
  Widget build(BuildContext context) {
    if (!_ready) {
      return LockinScaffold(
        title: 'Browsers and links',
        onBack: () => settingsBack(context),
        body: Center(
          child: Text(
            _fault ?? 'Reading this phone.',
            style: LockinType.body(LockinPalette.of(context)),
          ),
        ),
      );
    }
    final open = _config.hasLinkOpen() ? _config.linkOpen : LinkOpen();
    return BrowsersLinksScreen(
      choice: open.browser == LinkBrowserChoice.LINK_BROWSER_CHOICE_FIXED
          ? BrowserChoice.fixed
          : BrowserChoice.chooser,
      privateMode: _privateMode(open.privateBrowsing),
      readWebViews: _config.readWebviewUrls,
      requireExtension: _extensionFlow.enabled,
      forceSafeSearch: _config.forceSafeSearch,
      youtubeRestrictedMode: _config.youtubeRestrictedMode,
      firefoxExtensionMissing: _firefoxExtensionMissing,
      extensionBundled: _extensionBundled,
      browsers: _browsers,
      browserAppId: open.browserAppId,
      roleHeld: _roleHeld,
      fault: _fault,
      onBack: () => settingsBack(context),
      onChoice: (choice) =>
          unawaited(_save(_edited(_config, browser: _browserChoice(choice)))),
      onBrowser: (appId) => unawaited(
        _save(
          _edited(
            _config,
            browser: LinkBrowserChoice.LINK_BROWSER_CHOICE_FIXED,
            appId: appId,
          ),
        ),
      ),
      onPrivate: (mode) =>
          unawaited(_save(_edited(_config, private: _privateChoice(mode)))),
      onReadWebViews: (value) =>
          unawaited(_save(_edited(_config, webViews: value))),
      onRequireExtension: (value) => unawaited(_setExtensionRule(value)),
      onForceSafeSearch: (value) =>
          unawaited(_save(_edited(_config, forceSafeSearch: value))),
      onYoutubeRestrictedMode: (value) =>
          unawaited(_save(_edited(_config, youtubeRestrictedMode: value))),
      onExport: _exportExtension,
      onRequestRole: () => unawaited(_role()),
      extensionStatuses: _extensionStatuses,
      onOpenExtensionSettings: (appId) =>
          unawaited(_openExtensionSettings(appId)),
      remembered: _remembered,
      onForgetRemembered: (appId) => unawaited(_forget(appId)),
      browserSupportInfo: _browserSupportInfo,
    );
  }

  Future<void> _loadRemembered(Map<String, String> labels) async {
    // A test host never answers this channel. Do not wait on it before painting.
    try {
      final rows = await _extensionApi.unsupportedBrowsers();
      if (!mounted) return;
      setState(() {
        _remembered = [
          for (final row in rows)
            if ((row.appId ?? '').isNotEmpty)
              RememberedBrowser(
                appId: row.appId!,
                name: labels[row.appId] ?? row.appId!,
                reason: _reasonLine(row.reason),
              ),
        ];
      });
    } catch (_) {
      return;
    }
  }

  Future<void> _forget(String appId) async {
    Future<void> submit() => _extensionApi.forgetUnsupportedBrowser(
      appId,
      DateTime.now().millisecondsSinceEpoch,
    );
    try {
      await submit();
    } catch (error) {
      var result = EditResult.from(error);
      if ((result.reason ?? '').contains('edit_pending')) {
        try {
          await ref.read(policyRepoProvider).cancelEdit('');
          await submit();
          if (!mounted) return;
          await _load();
          return;
        } catch (retryError) {
          result = EditResult.from(retryError);
        }
      }
      if (!mounted) return;
      if (result.challengeId != null) {
        await openHeldEdit(context, result);
        if (!mounted) return;
        await _load();
        return;
      }
      setState(
        () => _fault =
            refusalLine(result, 'Forgetting this browser') ??
            'Could not forget it.',
      );
      return;
    }
    if (!mounted) return;
    await _load();
  }

  String _reasonLine(String? reason) {
    return switch (reason) {
      'engine' => 'Bundled browser engine',
      'links' => 'Opens web links',
      'screen' => 'Web view crossed sites',
      'traffic' => 'DNS names after a web view',
      _ => 'Unsupported browser',
    };
  }

  Future<void> _setExtensionRule(bool enabled) async {
    var rearmMinutes = 0;
    if (!enabled) {
      final chosen = await showRearmTimerSheet(
        context,
        title: 'Turn off Require extension?',
        subtitle: 'Choose when browsers should require the extension again.',
      );
      if (!mounted || chosen == null) return;
      rearmMinutes = chosen;
    }
    final repo = ref.read(policyRepoProvider);
    final next = _extensionFlow.deepCopy()..enabled = enabled;
    final result = await repo.applyFlow(next.writeToBuffer());
    if (!mounted) return;
    if (result.challengeId != null) {
      final passed = await openHeldEdit(context, result);
      if (!mounted) return;
      if (passed) {
        if (enabled) {
          await repo.cancelRearm('protection:active:require_extension');
        } else if (rearmMinutes > 0) {
          await repo.scheduleRearm(
            entity: 'protection',
            entityId: 'active',
            field: 'require_extension',
            rearmAtUnixMs:
                DateTime.now().millisecondsSinceEpoch + rearmMinutes * 60000,
            label: 'Require Browser Extension',
          );
        }
      }
      if (mounted) await _load();
      return;
    }
    final kind = result.kind;
    if (kind != null) {
      await _load();
      if (!mounted) return;
      openGrant(context, kind);
      return;
    }
    final line = refusalLine(
      result,
      enabled ? 'Turning this rule on' : 'Turning this rule off',
    );
    if (line != null) {
      setState(() => _fault = line);
      return;
    }
    if (enabled) {
      await repo.cancelRearm('protection:active:require_extension');
    } else if (rearmMinutes > 0) {
      await repo.scheduleRearm(
        entity: 'protection',
        entityId: 'active',
        field: 'require_extension',
        rearmAtUnixMs:
            DateTime.now().millisecondsSinceEpoch + rearmMinutes * 60000,
        label: 'Require Browser Extension',
      );
    }
    if (!mounted) return;
    setState(() {
      _extensionFlow = next;
      _fault = null;
    });
  }

  /// Re-reads the registration store. The page polls this while it is open.
  Future<void> _checkExtension() async {
    final missing = await _firefoxMissing(_browsers, _firefoxPackages);
    final statuses = await _readExtensionStatuses(
      _browsers,
      unsupportedPackages: _unsupportedPackages,
    );
    if (!mounted) return;
    setState(() {
      _firefoxExtensionMissing = missing;
      _extensionStatuses = statuses;
    });
  }

  Future<List<BrowserExtensionStatus>> _readExtensionStatuses(
    List<LinkBrowserOption> browsers, {
    Set<String> unsupportedPackages = const {},
  }) async {
    try {
      final registrations = await ref
          .read(deviceRepoProvider)
          .getBrowserRegistrations();
      final statuses = <BrowserExtensionStatus>[];
      for (final browser in browsers) {
        final registration = registrations.browsers.firstWhere(
          (row) => row.appId == browser.appId,
          orElse: () => BrowserRegistration(),
        );
        final catalogUnsupported = unsupportedPackages.contains(browser.appId);
        CapabilityReport? capabilities;
        if (registration.appId.isNotEmpty && !catalogUnsupported) {
          try {
            capabilities = await ref
                .read(deviceRepoProvider)
                .getExtensionCapabilities(registration.appId);
          } catch (_) {
            capabilities = null;
          }
        }
        statuses.add(
          _extensionStatusFrom(
            registration,
            browser.appId,
            browser.name,
            capabilities,
            catalogUnsupported: catalogUnsupported,
          ),
        );
      }
      return statuses;
    } catch (_) {
      return _extensionStatuses;
    }
  }

  /// Reads whether a signed .xpi ships in the APK. A detached engine or a test
  /// host answers false, which hides the export behind the note.
  Future<void> _checkBundled() async {
    var bundled = false;
    try {
      bundled = await _extensionApi.hasBundledExtension();
    } catch (_) {
      bundled = false;
    }
    if (!mounted) return;
    setState(() => _extensionBundled = bundled);
  }

  /// Copies the bundled .xpi to Downloads. Returns the toast message on success
  /// so the guide can swap step 3, or null after a refusal is shown.
  Future<String?> _exportExtension() async {
    try {
      return await _extensionApi.exportBundledExtension();
    } on PlatformException catch (error) {
      _toast(error.message ?? 'Could not export the extension.');
      return null;
    }
  }

  /// Opens the extension settings/setup page for the browser.
  /// On Linux desktop, navigates directly to `about:addons` / `chrome://extensions`.
  /// On Android, opens Lock-In's local loopback setup tab (`http://127.0.0.1:8796/setup`)
  /// because Fenix ignores `about:addons` VIEW intents and would otherwise reopen a blocked tab.
  Future<void> _openExtensionSettings(String appId) async {
    final deviceApi = defaultDeviceApi();
    try {
      final isAndroidPackage = appId.contains('.');
      final String settingsUrl;
      if (isAndroidPackage) {
        settingsUrl = 'http://127.0.0.1:8796/setup';
      } else if (appId == 'firefox' ||
          appId == 'zen' ||
          appId == 'librewolf' ||
          appId.startsWith('org.mozilla.')) {
        settingsUrl = 'about:addons';
      } else {
        settingsUrl = 'chrome://extensions';
      }
      await deviceApi.openLink(appId, settingsUrl, false);
    } catch (_) {
      _toast('Could not open browser extension settings.');
    }
  }

  /// Converts a BrowserRegistration and optional CapabilityReport to a UI status.
  BrowserExtensionStatus _extensionStatusFrom(
    BrowserRegistration reg,
    String browserAppId,
    String browserName,
    CapabilityReport? caps, {
    bool catalogUnsupported = false,
  }) {
    final heartbeat = reg.lastHeartbeatUnixMs.toInt();
    final paired =
        !catalogUnsupported &&
        heartbeat > 0 &&
        (reg.status == BrowserStatus.BROWSER_STATUS_CONNECTED ||
            reg.status == BrowserStatus.BROWSER_STATUS_STALE);
    final unsupported =
        catalogUnsupported ||
        reg.status == BrowserStatus.BROWSER_STATUS_FALLBACK;

    BrowserExtensionConnectionStatus status;
    if (paired) {
      status = BrowserExtensionConnectionStatus.connected;
    } else if (unsupported) {
      status = BrowserExtensionConnectionStatus.unsupported;
    } else {
      status = BrowserExtensionConnectionStatus.missing;
    }

    final detail = paired
        ? _lastSeen(reg)
        : (unsupported
              ? (browserAppId.contains('.')
                    ? 'Does not support extensions on Android.'
                    : 'Does not support browser extensions.')
              : '');

    return BrowserExtensionStatus(
      appId: reg.appId.isEmpty ? browserAppId : reg.appId,
      name: browserName,
      status: status,
      detail: detail,
      extensionVersion: reg.extensionVersion,
      privateBrowsingSupported: caps?.privateBrowsingSupported ?? false,
      privateBrowsingGranted: caps?.privateBrowsingGranted ?? false,
      dnrSupported: caps?.dnrSupported ?? false,
      dnrWithHostAccess: caps?.dnrWithHostAccess ?? false,
      offscreenDocuments: caps?.offscreenDocuments ?? false,
      capabilitiesReceivedAt: caps != null
          ? DateTime.now()
          : DateTime.fromMillisecondsSinceEpoch(0),
      capabilitiesReceived: caps != null,
    );
  }

  void _toast(String message) {
    if (!mounted) return;
    ScaffoldMessenger.of(context)
        .showSnackBar(SnackBar(content: Text(message)));
  }
}

/// True when an installed Firefox-class browser has no connected extension.
///
/// This reads `browser-registrations.pb`, the heartbeat store the enforcer writes
/// into device-protected storage, so Settings and the block screen agree.
Future<bool> _firefoxMissing(
  List<LinkBrowserOption> browsers,
  Set<String> firefoxPackages,
) async {
  for (final browser in browsers) {
    if (!firefoxPackages.contains(browser.appId)) continue;
    if (await _registrationMissing(browser.appId)) return true;
  }
  return false;
}

/// Missing means this browser has never completed a hello. A quiet or stale
/// heartbeat still means the extension is installed; enforcement applies the
/// freshness window when a site is actually open.
Future<bool> _registrationMissing(String appId) async {
  BrowserRegistrations registrations;
  try {
    final bytes = await defaultDeviceApi().getBrowserRegistrations();
    registrations = bytes.isEmpty
        ? BrowserRegistrations()
        : BrowserRegistrations.fromBuffer(bytes);
  } catch (_) {
    return true;
  }
  final row = registrations.browsers.firstWhere(
    (row) => row.appId == appId,
    orElse: () => BrowserRegistration(),
  );
  final heartbeat = row.lastHeartbeatUnixMs.toInt();
  return heartbeat <= 0 ||
      (row.status != BrowserStatus.BROWSER_STATUS_CONNECTED &&
          row.status != BrowserStatus.BROWSER_STATUS_STALE);
}

String _lastSeen(BrowserRegistration reg) {
  final at = reg.lastHeartbeatUnixMs.toInt();
  if (at <= 0) return '';
  final seconds = reg.heartbeatSeconds == 0 ? 15 : reg.heartbeatSeconds;
  final ageMs = DateTime.now().millisecondsSinceEpoch - at;
  if (ageMs <= seconds * 2 * 1000) return '';
  final age = Duration(milliseconds: ageMs);
  if (age.inMinutes < 1) return 'Last seen just now';
  if (age.inMinutes < 60) return 'Last seen ${age.inMinutes} min ago';
  if (age.inHours < 48) return 'Last seen ${age.inHours} h ago';
  return 'Last seen ${age.inDays} d ago';
}

WebConfig? _webConfig(PolicyBundle bundle) {
  if (!bundle.hasWeb()) return null;
  return bundle.web;
}

WebConfig _edited(
  WebConfig current, {
  LinkBrowserChoice? browser,
  String? appId,
  LinkPrivateChoice? private,
  bool? webViews,
  bool? forceSafeSearch,
  bool? youtubeRestrictedMode,
}) {
  final next = current.deepCopy();
  if (webViews != null) next.readWebviewUrls = webViews;
  if (forceSafeSearch != null) next.forceSafeSearch = forceSafeSearch;
  if (youtubeRestrictedMode != null) {
    next.youtubeRestrictedMode = youtubeRestrictedMode;
  }
  if (browser != null || appId != null || private != null) {
    final open = current.hasLinkOpen()
        ? current.linkOpen.deepCopy()
        : LinkOpen();
    if (browser != null) open.browser = browser;
    if (appId != null) open.browserAppId = appId;
    if (private != null) open.privateBrowsing = private;
    next.linkOpen = open;
  }
  return next;
}

Flow _browserExtensionFlow(PolicyBundle bundle) {
  for (final flow in bundle.flows) {
    if (flow.id == _browserExtensionFlowId) return flow.deepCopy();
  }
  return Flow(
    id: _browserExtensionFlowId,
    enabled: false,
    title: 'Browser extension',
  );
}

LinkBrowserChoice _browserChoice(BrowserChoice choice) {
  return switch (choice) {
    BrowserChoice.fixed => LinkBrowserChoice.LINK_BROWSER_CHOICE_FIXED,
    BrowserChoice.chooser => LinkBrowserChoice.LINK_BROWSER_CHOICE_ASK,
  };
}

PrivateMode _privateMode(LinkPrivateChoice choice) {
  return switch (choice) {
    LinkPrivateChoice.LINK_PRIVATE_CHOICE_ON => PrivateMode.on,
    LinkPrivateChoice.LINK_PRIVATE_CHOICE_ASK => PrivateMode.ask,
    _ => PrivateMode.off,
  };
}

LinkPrivateChoice _privateChoice(PrivateMode mode) {
  return switch (mode) {
    PrivateMode.off => LinkPrivateChoice.LINK_PRIVATE_CHOICE_OFF,
    PrivateMode.on => LinkPrivateChoice.LINK_PRIVATE_CHOICE_ON,
    PrivateMode.ask => LinkPrivateChoice.LINK_PRIVATE_CHOICE_ASK,
  };
}
