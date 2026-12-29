import 'dart:async';
import 'dart:io' show exitCode;
import 'dart:ui' show PlatformDispatcher;

import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:lockin_enforcer/lockin_enforcer.dart';
import 'package:lockin_ui/lockin_ui.dart';

import 'buddy/buddy_provider.dart';
import 'buddy/ledger.dart';
import 'buddy/session.dart';
import 'buddy/wire_session.dart';
import 'ask_watch.dart';
import 'cli_status.dart';
import 'rules/classify_watch.dart';
import 'data/device_repo.dart';
import 'data/host_events.dart';
import 'data/link_repo.dart';
import 'data/lockin_log.dart';
import 'data/providers.dart';
import 'device/app_lock.dart';
import 'device/linux_device_api.dart';
import 'enforcer_provider.dart';
import 'link/link_page.dart';
import 'onboarding/onboarding.dart';
import 'review_route.dart';
import 'router.dart';
import 'rules/night_recovery.dart';
import 'updates/update_controller.dart';

export 'enforcer_provider.dart';
export 'router.dart';

String? _desktopStartRoute;

Future<void> main(List<String> args) async {
  final cliCommand = parseCliArgs(args);
  if (cliCommand.kind != CliCommandKind.gui) {
    exitCode = await runCliCommand(cliCommand);
    return;
  }
  WidgetsFlutterBinding.ensureInitialized();
  for (final arg in args) {
    if (arg.startsWith('--route=')) {
      final route = arg.substring('--route='.length).trim();
      if (route == '/rules/night' ||
          route == '/network' ||
          route == '/network/blocked' ||
          route == '/settings/device') {
        _desktopStartRoute = route;
      }
      if (route.startsWith('/')) {
        askRouteEvents.add(route);
      }
    }
  }
  FlutterError.onError = (details) {
    LockinLog.event(
      operation: 'flutter_error',
      outcome: 'failure',
      reason: details.exception.runtimeType.toString(),
      stackTrace: details.stack,
    );
    FlutterError.presentError(details);
  };
  PlatformDispatcher.instance.onError = (error, stackTrace) {
    LockinLog.event(
      operation: 'platform_error',
      outcome: 'failure',
      reason: error.runtimeType.toString(),
      stackTrace: stackTrace,
    );
    return false;
  };
  await PopularTargets.ensureLoaded();
  bindHostEvents();
  ensureAskWatch();
  ensureReviewRoute();
  final enforcer = Enforcer();
  startHeldClassify(enforcer);
  final onboarding = await Onboarding.open();
  await loadAppLockEnabled();
  // Paint the shell first. The relay dial runs after the first frame so a
  // slow or down relay cannot hold the splash open.
  final fallbackLedger = BuddyLedger.night();
  runApp(
    ProviderScope(
      overrides: [
        enforcerProvider.overrideWithValue(enforcer),
        ...liveRepoOverrides(enforcer),
        buddyLiveProvider.overrideWithValue(true),
        onboardingProvider.overrideWith((ref) => onboarding),
        liveBuddySessionProvider.overrideWith((ref) => null),
        buddyLedgerProvider.overrideWith((ref) {
          final session = ref.watch(liveBuddySessionProvider);
          if (session is BuddySession) return session.phone.ledger;
          return fallbackLedger;
        }, disposeNotifier: false),
      ],
      child: const LockinApp(),
    ),
  );
}

/// Standalone entrypoint for [LinkChooserActivity]: no app lock, no navigation
/// into Lock-In, one-and-done browser handoff.
@pragma('vm:entry-point')
Future<void> linkMain() async {
  WidgetsFlutterBinding.ensureInitialized();
  bindHostEvents();
  final device = defaultDeviceApi();
  runApp(
    ProviderScope(
      overrides: [
        deviceRepoProvider.overrideWithValue(HostDeviceRepo(device)),
        linkRepoProvider.overrideWithValue(HostLinkRepo(device)),
      ],
      child: const LinkRedirectApp(),
    ),
  );
}

class LinkRedirectApp extends StatelessWidget {
  const LinkRedirectApp({super.key});

  @override
  Widget build(BuildContext context) {
    return MaterialApp(
      title: 'Open link',
      debugShowCheckedModeBanner: false,
      theme: LockinTheme.light(),
      darkTheme: LockinTheme.dark(),
      home: const LinkOpenPage(standalone: true),
    );
  }
}

class LockinApp extends ConsumerStatefulWidget {
  const LockinApp({super.key});

  @override
  ConsumerState<LockinApp> createState() => _LockinAppState();
}

class _LockinAppState extends ConsumerState<LockinApp>
    with WidgetsBindingObserver {
  static const _desktopRoute = MethodChannel('lockin.desktop/route');
  late final GoRouter _router = lockinRouter(initialRoute: _desktopStartRoute);
  bool _unlocked = !appLockEnabled.value;
  bool _authBusy = false;
  bool _challengeOpen = false;
  var _buddyAttachStarted = false;
  Timer? _buddyRetryTimer;
  Completer<void>? _buddyRetryWait;

  @override
  void initState() {
    super.initState();
    WidgetsBinding.instance.addObserver(this);
    appLockEnabled.addListener(_onAppLockChanged);
    bindHostEvents();
    ensureAskWatch();
    ensureReviewRoute();
    if (isLinuxDesktop) {
      _desktopRoute.setMethodCallHandler((call) async {
        final route = call.arguments;
        if (call.method != 'open' || route is! String) return;
        if (route != '/rules/night' &&
            route != '/network' &&
            route != '/network/blocked' &&
            route != '/settings/device') {
          return;
        }
        _router.go(route);
      });
    }
    if (appLockEnabled.value) _unlocked = false;
    // The warmed Android engine can run before an Activity presents a frame.
    unawaited(_attachBuddy());
    WidgetsBinding.instance.addPostFrameCallback((_) {
      ref.read(updateControllerProvider.notifier).startAutoCheck();
    });
  }

  Future<void> _attachBuddy() async {
    if (_buddyAttachStarted) return;
    _buddyAttachStarted = true;
    final enforcer = ref.read(enforcerProvider);
    final deviceRepo = ref.read(deviceRepoProvider);
    final networkRepo = ref.read(networkRepoProvider);
    while (mounted) {
      final started = DateTime.now();
      final opened = await BuddySession.open(
        enforcer: enforcer,
        readInstalledApps: deviceRepo.installedApps,
        readDeviceState: deviceRepo.state,
        readNetworkRuntime: networkRepo.runtime,
      );
      if (!mounted) return;
      if (opened != null) {
        wireLiveBuddySession(ref, opened);
        return;
      }
      final rest =
          deviceSyncInterval(handshakePending: false) -
          DateTime.now().difference(started);
      if (rest > Duration.zero) {
        final wait = Completer<void>();
        _buddyRetryWait = wait;
        _buddyRetryTimer = Timer(rest, () {
          if (!wait.isCompleted) wait.complete();
        });
        await wait.future;
        _buddyRetryTimer = null;
        _buddyRetryWait = null;
      }
    }
  }

  @override
  void dispose() {
    _buddyRetryTimer?.cancel();
    _buddyRetryTimer = null;
    final wait = _buddyRetryWait;
    _buddyRetryWait = null;
    if (wait != null && !wait.isCompleted) wait.complete();
    if (isLinuxDesktop) _desktopRoute.setMethodCallHandler(null);
    WidgetsBinding.instance.removeObserver(this);
    appLockEnabled.removeListener(_onAppLockChanged);
    _router.dispose();
    super.dispose();
  }

  void _onAppLockChanged() {
    if (!mounted) return;
    setState(() {
      if (!appLockEnabled.value) {
        _unlocked = true;
      }
    });
  }

  @override
  void didChangeAppLifecycleState(AppLifecycleState state) {
    if (state == AppLifecycleState.resumed && mounted) {
      final session = ref.read(liveBuddySessionProvider);
      if (session != null) unawaited(session.push());
    }
    // The password window takes focus. That is not leaving the app.
    if (isAuthenticatingDeviceLock || _authBusy) return;
    final sinceAuth =
        DateTime.now().millisecondsSinceEpoch - lastDeviceLockAuthUnixMs;
    if (sinceAuth >= 0 && sinceAuth < 3000) return;
    final background =
        state == AppLifecycleState.paused || state == AppLifecycleState.hidden;
    if (background) revealedProfiles.clear();
    if (!appLockEnabled.value || !background) return;
    if (_unlocked) setState(() => _unlocked = false);
  }

  Future<void> _openNightEnd() async {
    final pending = _router.push<bool>('/rules/night/end');
    if (mounted) setState(() => _challengeOpen = true);
    try {
      await pending;
    } finally {
      if (mounted) setState(() => _challengeOpen = false);
    }
  }

  Future<void> _promptUnlock() async {
    if (_authBusy || !appLockEnabled.value || _unlocked) return;
    if (mounted) setState(() => _authBusy = true);
    final ok = await authenticateDeviceLock();
    if (!mounted) return;
    setState(() {
      _authBusy = false;
      if (ok) _unlocked = true;
    });
  }

  @override
  Widget build(BuildContext context) {
    return MaterialApp.router(
      title: 'Lock-In',
      debugShowCheckedModeBanner: false,
      theme: LockinTheme.light(),
      darkTheme: LockinTheme.dark(),
      routerConfig: _router,
      builder: (context, child) {
        // The navigator stays mounted so End tonight can push the protection
        // check and pop back. While the app is locked, that navigator is
        // covered and not painted.
        final cover = appLockEnabled.value && !_unlocked && !_challengeOpen;
        final page = TickerMode(
          enabled: !cover,
          child: Offstage(
            offstage: cover,
            child: child ?? const SizedBox.shrink(),
          ),
        );
        if (!cover) return page;
        return Stack(
          children: [
            page,
            Positioned.fill(
              child: NightRecovery(
                lockScreen: true,
                unlocking: _authBusy,
                onUnlock: () => unawaited(_promptUnlock()),
                openProtectedEnd: _openNightEnd,
              ),
            ),
          ],
        );
      },
    );
  }
}
