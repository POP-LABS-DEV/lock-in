import 'dart:async';
import 'dart:convert';
import 'dart:io';
import 'dart:typed_data';

import 'package:crypto/crypto.dart';
import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lockin/data/host_events.dart';
import 'package:lockin/data/providers.dart';
import 'package:lockin/device_api.g.dart';
import 'package:lockin/settings/app_updates_page.dart';
import 'package:lockin/updates/github_release_client.dart';
import 'package:lockin/updates/update_config.dart';
import 'package:lockin/updates/update_controller.dart';
import 'package:lockin/updates/update_models.dart';
import 'package:lockin/updates/update_sig.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

import 'fakes/repo_fakes.dart';

class _LoopbackHttpOverrides extends HttpOverrides {}

void main() {
  group('release asset names and signatures', () {
    test('rejects traversal and path separators in asset names', () {
      expect(isSafeReleaseAssetName('lockin-android-2.0.1.apk'), isTrue);
      expect(isSafeReleaseAssetName('../evil.apk'), isFalse);
      expect(isSafeReleaseAssetName('foo/bar.apk'), isFalse);
      expect(isSafeReleaseAssetName('foo\\\\bar.apk'), isFalse);
      expect(
        ReleaseAsset.fromJson({
          'name': '../escape.apk',
          'sha256': 'a' * 64,
          'size': 12,
        }),
        isNull,
      );
    });

    test('accepts a valid Ed25519 release manifest signature', () {
      const json = '{"schema":1,"version":"2.0.1","versionCode":5}';
      expect(
        verifyReleaseManifest(
          pubkeyHex: '03a107bff3ce10be1d70dd18e74bc09967e4d6309ba50d5f1ddc8664125531b8',
          manifestJson: json,
          sigHex: '45c07ebebb1abd7722441c5b084f9d6de9da5cb05c4a789db4f03699851a12159664eab21b8cb7e7eda39bb1072aeaadf6743e14a3050fa0e8675973e683770c',
        ),
        isTrue,
      );
      expect(
        verifyReleaseManifest(
          pubkeyHex: '03a107bff3ce10be1d70dd18e74bc09967e4d6309ba50d5f1ddc8664125531b8',
          manifestJson: '{"schema":1,"version":"2.0.9","versionCode":5}',
          sigHex: '45c07ebebb1abd7722441c5b084f9d6de9da5cb05c4a789db4f03699851a12159664eab21b8cb7e7eda39bb1072aeaadf6743e14a3050fa0e8675973e683770c',
        ),
        isFalse,
      );
    });
  });

  group('compareSemver', () {
    test('compares strict X.Y.Z with optional v and +build', () {
      expect(compareSemver('2.0.1', '2.0.0'), greaterThan(0));
      expect(compareSemver('v2.1.0+10', '2.0.99'), greaterThan(0));
      expect(compareSemver('2.0.0', '2.0.0+4'), equals(0));
      expect(compareSemver('1.9.9', '2.0.0'), lessThan(0));
      expect(compareSemver('bad', '2.0.0'), isNull);
    });
  });

  group('GitHubReleaseClient', () {
    setUp(() => HttpOverrides.global = _LoopbackHttpOverrides());
    tearDown(() => HttpOverrides.global = null);

    test('authenticates API calls, strips Authorization on cross-host 302 redirect, and verifies SHA-256', () async {
      final binaryBytes = utf8.encode('fake-signed-lockin-apk-payload');
      final binarySha = sha256.convert(binaryBytes).toString();
      final manifestJson = jsonEncode({
        'schema': 1,
        'version': '2.0.1',
        'versionCode': 5,
        'tag': 'v2.0.1',
        'publishedAt': '2026-12-04T23:30:00Z',
        'notes': 'Self-update release',
        'assets': {
          'android_apk': {
            'name': 'lockin-android-2.0.1.apk',
            'sha256': binarySha,
            'size': binaryBytes.length,
          },
        },
      });
      final manifestSig = 'a' * 128;

      // Separate CDN server (different port -> cross-origin) verifying Authorization is stripped.
      String? cdnSeenAuth;
      final cdnServer = await HttpServer.bind(InternetAddress.loopbackIPv4, 0);
      addTearDown(() => cdnServer.close(force: true));
      cdnServer.listen((req) async {
        cdnSeenAuth = req.headers.value(HttpHeaders.authorizationHeader);
        if (req.uri.path == '/cdn/lockin-android-2.0.1.apk') {
          req.response
            ..statusCode = HttpStatus.ok
            ..contentLength = binaryBytes.length
            ..add(binaryBytes);
        } else {
          req.response.statusCode = HttpStatus.notFound;
        }
        await req.response.close();
      });

      String? apiSeenAuth;
      final apiServer = await HttpServer.bind(InternetAddress.loopbackIPv4, 0);
      addTearDown(() => apiServer.close(force: true));
      apiServer.listen((req) async {
        apiSeenAuth = req.headers.value(HttpHeaders.authorizationHeader);
        if (req.uri.path == '/repos/owner/releases/releases/latest') {
          final payload = jsonEncode({
            'tag_name': 'v2.0.1',
            'assets': [
              {
                'name': 'release.json',
                'url':
                    'http://127.0.0.1:${apiServer.port}/repos/owner/releases/releases/assets/1',
              },
              {
                'name': 'release.json.sig',
                'url':
                    'http://127.0.0.1:${apiServer.port}/repos/owner/releases/releases/assets/2',
              },
              {
                'name': 'lockin-android-2.0.1.apk',
                'url':
                    'http://127.0.0.1:${apiServer.port}/repos/owner/releases/releases/assets/3',
              },
            ],
          });
          req.response
            ..statusCode = HttpStatus.ok
            ..write(payload);
        } else if (req.uri.path.endsWith('/assets/1')) {
          req.response
            ..statusCode = HttpStatus.ok
            ..write(manifestJson);
        } else if (req.uri.path.endsWith('/assets/2')) {
          req.response
            ..statusCode = HttpStatus.ok
            ..write(manifestSig);
        } else if (req.uri.path.endsWith('/assets/3')) {
          req.response
            ..statusCode = HttpStatus.movedTemporarily
            ..headers.set(
              HttpHeaders.locationHeader,
              'http://127.0.0.1:${cdnServer.port}/cdn/lockin-android-2.0.1.apk',
            );
        } else {
          req.response.statusCode = HttpStatus.notFound;
        }
        await req.response.close();
      });

      final client = GitHubReleaseClient(
        config: const UpdateConfig(
          repo: 'owner/releases',
          token: 'secret-pat-123',
          pubkeyHex: '',
          compiledVersion: '2.0.0',
          compiledBuild: 4,
        ),
        apiBaseUri: Uri.parse('http://127.0.0.1:${apiServer.port}'),
        allowLoopbackHttp: true,
        verifyManifest: (_, _, _) async => true,
      );

      final fetched = await client.fetchLatest(currentVersion: '2.0.0');
      expect(apiSeenAuth, equals('Bearer secret-pat-123'));
      expect(fetched.manifest.version, equals('2.0.1'));
      expect(fetched.manifest.versionCode, equals(5));
      expect(fetched.manifestSigHex, equals(manifestSig));

      final tmpDir = await Directory.systemTemp.createTemp('lockin-upd-');
      addTearDown(() => tmpDir.delete(recursive: true));
      final dest = File('${tmpDir.path}/lockin-android-2.0.1.apk');
      final progressSamples = <double>[];
      final downloaded = await client.downloadVerifiedAsset(
        assetUrl: fetched.assetDownloadUrls['lockin-android-2.0.1.apk']!,
        destination: dest,
        expectedSha256: binarySha,
        expectedSize: binaryBytes.length,
        currentVersion: '2.0.0',
        onProgress: progressSamples.add,
      );
      expect(await downloaded.exists(), isTrue);
      expect(cdnSeenAuth, isNull);
      expect(progressSamples, isNotEmpty);
      expect(progressSamples.last, closeTo(1.0, 0.001));

      // Corrupted checksum throws and cleans up temp file.
      await expectLater(
        () => client.downloadVerifiedAsset(
          assetUrl: fetched.assetDownloadUrls['lockin-android-2.0.1.apk']!,
          destination: File('${tmpDir.path}/bad.apk'),
          expectedSha256: '0' * 64,
          expectedSize: binaryBytes.length,
          currentVersion: '2.0.0',
        ),
        throwsA(isA<ReleaseClientException>()),
      );
    });

    test('fetches public releases without an Authorization header when token is empty', () async {
      final manifestJson = jsonEncode({
        'schema': 1,
        'version': '1.3.0',
        'versionCode': 10,
        'tag': 'v1.3.0',
        'publishedAt': '2026-12-29T05:00:00Z',
        'notes': 'Public release',
        'assets': <String, Object?>{},
      });
      final manifestSig = 'b' * 128;

      String? seenAuth;
      final apiServer = await HttpServer.bind(InternetAddress.loopbackIPv4, 0);
      addTearDown(() => apiServer.close(force: true));
      apiServer.listen((req) async {
        seenAuth = req.headers.value(HttpHeaders.authorizationHeader);
        if (req.uri.path == '/repos/POP-LABS-DEV/lock-in/releases/latest') {
          req.response
            ..statusCode = HttpStatus.ok
            ..write(
              jsonEncode({
                'tag_name': 'v1.3.0',
                'assets': [
                  {
                    'name': 'release.json',
                    'url':
                        'http://127.0.0.1:${apiServer.port}/assets/release.json',
                  },
                  {
                    'name': 'release.json.sig',
                    'url':
                        'http://127.0.0.1:${apiServer.port}/assets/release.json.sig',
                  },
                ],
              }),
            );
        } else if (req.uri.path == '/assets/release.json') {
          req.response
            ..statusCode = HttpStatus.ok
            ..write(manifestJson);
        } else if (req.uri.path == '/assets/release.json.sig') {
          req.response
            ..statusCode = HttpStatus.ok
            ..write(manifestSig);
        } else {
          req.response.statusCode = HttpStatus.notFound;
        }
        await req.response.close();
      });

      const cfg = UpdateConfig(
        repo: 'POP-LABS-DEV/lock-in',
        token: '',
        pubkeyHex: '',
        compiledVersion: '1.2.0',
        compiledBuild: 9,
      );
      expect(cfg.isConfigured, isTrue);

      final client = GitHubReleaseClient(
        config: cfg,
        apiBaseUri: Uri.parse('http://127.0.0.1:${apiServer.port}'),
        allowLoopbackHttp: true,
        verifyManifest: (_, _, _) async => true,
      );
      final fetched = await client.fetchLatest(currentVersion: '1.2.0');
      expect(seenAuth, isNull);
      expect(fetched.manifest.version, equals('1.3.0'));
    });
  });

  group('UpdateController', () {
    setUp(() => HttpOverrides.global = _LoopbackHttpOverrides());
    tearDown(() => HttpOverrides.global = null);

    test('blocks install when Protect App From Overwrite is ON and installs once OFF', () async {
      final binaryBytes = utf8.encode('signed-apk-content');
      final binarySha = sha256.convert(binaryBytes).toString();
      final manifestJson = jsonEncode({
        'schema': 1,
        'version': '2.0.1',
        'versionCode': 5,
        'tag': 'v2.0.1',
        'publishedAt': '2026-12-04T23:30:00Z',
        'notes': 'Bug fixes',
        'assets': {
          'android_apk': {
            'name': 'lockin-android-2.0.1.apk',
            'sha256': binarySha,
            'size': binaryBytes.length,
          },
        },
      });
      final server = await HttpServer.bind(InternetAddress.loopbackIPv4, 0);
      addTearDown(() => server.close(force: true));
      server.listen((req) async {
        if (req.uri.path.endsWith('/releases/latest')) {
          req.response
            ..statusCode = HttpStatus.ok
            ..write(
              jsonEncode({
                'tag_name': 'v2.0.1',
                'assets': [
                  {
                    'name': 'release.json',
                    'url': 'http://127.0.0.1:${server.port}/manifest',
                  },
                  {
                    'name': 'release.json.sig',
                    'url': 'http://127.0.0.1:${server.port}/sig',
                  },
                  {
                    'name': 'lockin-android-2.0.1.apk',
                    'url': 'http://127.0.0.1:${server.port}/apk',
                  },
                ],
              }),
            );
        } else if (req.uri.path == '/manifest') {
          req.response
            ..statusCode = HttpStatus.ok
            ..write(manifestJson);
        } else if (req.uri.path == '/sig') {
          req.response
            ..statusCode = HttpStatus.ok
            ..write('b' * 128);
        } else if (req.uri.path == '/apk') {
          req.response
            ..statusCode = HttpStatus.ok
            ..add(binaryBytes);
        }
        await req.response.close();
      });

      final fakeDevice = FakeDeviceRepo()
        ..fakeVersionInfo = AppVersionInfo(
          versionName: '2.0.0',
          versionCode: 4,
          platform: 'android',
          canSelfUpdate: true,
          silentInstallSupported: true,
          protectAppOverwrite: true,
          unavailableReason: '',
        );

      final tmpDir = await Directory.systemTemp.createTemp('lockin-ctrl-');
      addTearDown(() => tmpDir.delete(recursive: true));

      const cfg = UpdateConfig(
        repo: 'owner/releases',
        token: 'tok',
        pubkeyHex: '',
        compiledVersion: '2.0.0',
        compiledBuild: 4,
      );
      final container = ProviderContainer(
        overrides: [
          deviceRepoProvider.overrideWithValue(fakeDevice),
          updateConfigProvider.overrideWithValue(cfg),
          releaseClientProvider.overrideWithValue(
            GitHubReleaseClient(
              config: cfg,
              apiBaseUri: Uri.parse('http://127.0.0.1:${server.port}'),
              allowLoopbackHttp: true,
              verifyManifest: (_, _, _) async => true,
            ),
          ),
          updateDownloadDirProvider.overrideWithValue(() async => tmpDir),
        ],
      );
      addTearDown(container.dispose);

      final ctrl = container.read(updateControllerProvider.notifier);
      await ctrl.checkNow();
      expect(
        container.read(updateControllerProvider).phase,
        equals(UpdatePhase.blockedOverwrite),
      );
      await ctrl.downloadAndInstall();
      expect(fakeDevice.installCalls, isEmpty);

      // Turn off Protect App From Overwrite and install.
      fakeDevice.fakeVersionInfo = AppVersionInfo(
        versionName: '2.0.0',
        versionCode: 4,
        platform: 'android',
        canSelfUpdate: true,
        silentInstallSupported: true,
        protectAppOverwrite: false,
        unavailableReason: '',
      );
      await ctrl.downloadAndInstall();
      expect(fakeDevice.installCalls.length, equals(1));
      expect(
        container.read(updateControllerProvider).phase,
        equals(UpdatePhase.installed),
      );
    });

    test(
      'streams native install progress and recovers cleanly when cancelled',
      () async {
        final binaryBytes = utf8.encode('signed-apk-content-2');
        final binarySha = sha256.convert(binaryBytes).toString();
        final manifestJson = jsonEncode({
          'schema': 1,
          'version': '2.0.2',
          'versionCode': 6,
          'tag': 'v2.0.2',
          'publishedAt': '2026-12-21T20:00:00Z',
          'notes': 'Progress bar',
          'assets': {
            'android_apk': {
              'name': 'lockin-android-2.0.2.apk',
              'sha256': binarySha,
              'size': binaryBytes.length,
            },
          },
        });
        var apkHits = 0;
        final server = await HttpServer.bind(InternetAddress.loopbackIPv4, 0);
        addTearDown(() => server.close(force: true));
        server.listen((req) async {
          if (req.uri.path.endsWith('/releases/latest')) {
            req.response
              ..statusCode = HttpStatus.ok
              ..write(
                jsonEncode({
                  'tag_name': 'v2.0.2',
                  'assets': [
                    {
                      'name': 'release.json',
                      'url': 'http://127.0.0.1:${server.port}/manifest',
                    },
                    {
                      'name': 'release.json.sig',
                      'url': 'http://127.0.0.1:${server.port}/sig',
                    },
                    {
                      'name': 'lockin-android-2.0.2.apk',
                      'url': 'http://127.0.0.1:${server.port}/apk',
                    },
                  ],
                }),
              );
          } else if (req.uri.path == '/manifest') {
            req.response
              ..statusCode = HttpStatus.ok
              ..write(manifestJson);
          } else if (req.uri.path == '/sig') {
            req.response
              ..statusCode = HttpStatus.ok
              ..write('c' * 128);
          } else if (req.uri.path == '/apk') {
            apkHits += 1;
            req.response
              ..statusCode = HttpStatus.ok
              ..contentLength = binaryBytes.length
              ..add(binaryBytes);
          }
          await req.response.close();
        });

        final installCompleter = Completer<AppUpdateInstallResult>();
        final fakeDevice = _ControllableInstallDeviceRepo(installCompleter)
          ..fakeVersionInfo = AppVersionInfo(
            versionName: '2.0.0',
            versionCode: 4,
            platform: 'android',
            canSelfUpdate: true,
            silentInstallSupported: false,
            protectAppOverwrite: false,
            unavailableReason: '',
          );

        final tmpDir = await Directory.systemTemp.createTemp('lockin-prog-');
        addTearDown(() => tmpDir.delete(recursive: true));

        const cfg = UpdateConfig(
          repo: 'owner/releases',
          token: 'tok',
          pubkeyHex: '',
          compiledVersion: '2.0.0',
          compiledBuild: 4,
        );
        final container = ProviderContainer(
          overrides: [
            deviceRepoProvider.overrideWithValue(fakeDevice),
            updateConfigProvider.overrideWithValue(cfg),
            releaseClientProvider.overrideWithValue(
              GitHubReleaseClient(
                config: cfg,
                apiBaseUri: Uri.parse('http://127.0.0.1:${server.port}'),
                allowLoopbackHttp: true,
                verifyManifest: (_, _, _) async => true,
              ),
            ),
            updateDownloadDirProvider.overrideWithValue(() async => tmpDir),
          ],
        );
        addTearDown(container.dispose);

        final ctrl = container.read(updateControllerProvider.notifier);
        await ctrl.checkNow();
        expect(
          container.read(updateControllerProvider).phase,
          UpdatePhase.available,
        );

        final future = ctrl.downloadAndInstall();
        await fakeDevice.started.future;

        updateProgressEvents.add(
          const UpdateProgressEvent(
            stage: 'staging',
            progress: 0.65,
            message: 'Preparing installer...',
          ),
        );
        await Future<void>.delayed(Duration.zero);
        var current = container.read(updateControllerProvider);
        expect(current.phase, UpdatePhase.installing);
        expect(current.installProgress, closeTo(0.65, 0.001));
        expect(current.progressDetail, contains('65%'));

        updateProgressEvents.add(
          const UpdateProgressEvent(
            stage: 'awaiting_confirmation',
            progress: -1,
            message: 'Confirm the update prompt to finish installing.',
          ),
        );
        await Future<void>.delayed(Duration.zero);
        current = container.read(updateControllerProvider);
        expect(current.phase, UpdatePhase.installing);
        expect(current.installProgress, isNull);

        // User cancels Android's confirmation dialog -> returns to available, not stuck!
        installCompleter.complete(
          AppUpdateInstallResult(
            status: 'cancelled',
            message: 'Update installation was cancelled.',
          ),
        );
        await future;
        current = container.read(updateControllerProvider);
        expect(current.phase, UpdatePhase.available);
        expect(current.installProgress, isNull);
        expect(apkHits, 1);

        // Retry reuses the already-verified APK without re-downloading.
        fakeDevice.nextResult = AppUpdateInstallResult(
          status: 'installed',
          message: 'Update installed.',
        );
        await ctrl.downloadAndInstall();
        expect(apkHits, 1);
        expect(
          container.read(updateControllerProvider).phase,
          UpdatePhase.installed,
        );
      },
    );

    testWidgets(
      'automatic checks stay off when the setting says so, and a manual check still runs',
      (tester) async {
        final policy = FakePolicyRepo()
          ..bundle = PolicyBundle(
            settings: LockinSettings(
              dayStartsMinute: 240,
              disableAutoUpdateChecks: true,
            ),
          ).writeToBuffer();
        final client = _CountingReleaseClient(_configured);
        final container = _updateContainer(policy: policy, client: client);
        addTearDown(container.dispose);
        final ctrl = container.read(updateControllerProvider.notifier);

        await ctrl.startAutoCheck();
        expect(
          container.read(updateControllerProvider).autoCheckEnabled,
          isFalse,
        );
        await tester.pump(const Duration(hours: 7));
        expect(client.fetches, 0);

        await ctrl.checkNow();
        expect(client.fetches, 1);

        await ctrl.setAutoCheckEnabled(true);
        final saved = PolicyBundle.fromBuffer(policy.bundle);
        expect(saved.settings.disableAutoUpdateChecks, isFalse);
        expect(saved.settings.dayStartsMinute, 240);
        expect(
          container.read(updateControllerProvider).autoCheckEnabled,
          isTrue,
        );
        await tester.pump(const Duration(seconds: 5));
        expect(client.fetches, 2);

        await ctrl.setAutoCheckEnabled(false);
        expect(
          PolicyBundle.fromBuffer(policy.bundle)
              .settings
              .disableAutoUpdateChecks,
          isTrue,
        );
        final before = client.fetches;
        await tester.pump(const Duration(hours: 7));
        expect(client.fetches, before);
      },
    );

    test('a failed settings read leaves automatic checks on', () async {
      final policy = FakePolicyRepo()..bundle = Uint8List.fromList([0xFF]);
      final container = _updateContainer(policy: policy);
      addTearDown(container.dispose);
      await container
          .read(updateControllerProvider.notifier)
          .refreshLocalInfo();
      expect(container.read(updateControllerProvider).autoCheckEnabled, isTrue);
    });
  });

  testWidgets('AppUpdatesPage renders installed build and check button', (
    tester,
  ) async {
    tester.view.physicalSize = const Size(800, 2400);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    final fakeDevice = FakeDeviceRepo();
    await tester.pumpWidget(
      ProviderScope(
        overrides: [deviceRepoProvider.overrideWithValue(fakeDevice)],
        child: MaterialApp(
          theme: LockinTheme.dark(),
          home: const AppUpdatesPage(),
        ),
      ),
    );
    await tester.pumpAndSettle();

    expect(find.text('App Updates'), findsOneWidget);
    expect(find.text('v2.0.0 (build 4)'), findsOneWidget);
    expect(find.text('Check for Updates'), findsOneWidget);
    expect(find.text('Automatic update checks'), findsOneWidget);
    expect(find.text('Source code on GitHub'), findsOneWidget);
  });

  testWidgets(
    'the auto-check switch persists and the GitHub row opens the repo',
    (tester) async {
      tester.view.physicalSize = const Size(800, 2400);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      final policy = FakePolicyRepo();
      final link = FakeLinkRepo();
      await tester.pumpWidget(
        ProviderScope(
          overrides: [
            deviceRepoProvider.overrideWithValue(FakeDeviceRepo()),
            policyRepoProvider.overrideWithValue(policy),
            linkRepoProvider.overrideWithValue(link),
          ],
          child: MaterialApp(
            theme: LockinTheme.dark(),
            home: const AppUpdatesPage(),
          ),
        ),
      );
      await tester.pumpAndSettle();

      await tester.ensureVisible(find.byType(Switch));
      await tester.tap(find.byType(Switch));
      await tester.pumpAndSettle();
      expect(
        PolicyBundle.fromBuffer(policy.bundle).settings.disableAutoUpdateChecks,
        isTrue,
      );

      await tester.ensureVisible(find.text('Source code on GitHub'));
      await tester.tap(find.text('Source code on GitHub'));
      await tester.pumpAndSettle();
      expect(link.opened, hasLength(1));
      expect(link.opened.single.url, lockinSourceCodeUrl);
      expect(link.opened.single.privateTab, isFalse);
    },
  );
}

const _configured = UpdateConfig(
  repo: 'owner/releases',
  token: 'tok',
  pubkeyHex: '',
  compiledVersion: '2.0.0',
  compiledBuild: 4,
);

ProviderContainer _updateContainer({
  required FakePolicyRepo policy,
  GitHubReleaseClient? client,
}) {
  return ProviderContainer(
    overrides: [
      deviceRepoProvider.overrideWithValue(FakeDeviceRepo()),
      policyRepoProvider.overrideWithValue(policy),
      updateConfigProvider.overrideWithValue(_configured),
      if (client != null) releaseClientProvider.overrideWithValue(client),
    ],
  );
}

class _CountingReleaseClient extends GitHubReleaseClient {
  _CountingReleaseClient(UpdateConfig config)
    : super(
        config: config,
        apiBaseUri: Uri.parse('http://127.0.0.1:9'),
        allowLoopbackHttp: true,
        verifyManifest: (_, _, _) async => true,
      );

  int fetches = 0;

  @override
  Future<FetchedRelease> fetchLatest({required String currentVersion}) async {
    fetches += 1;
    throw const ReleaseClientException('offline');
  }
}

class _ControllableInstallDeviceRepo extends FakeDeviceRepo {
  _ControllableInstallDeviceRepo(this._firstResult);

  final Completer<AppUpdateInstallResult> _firstResult;
  final Completer<void> started = Completer<void>();
  AppUpdateInstallResult? nextResult;
  int _calls = 0;

  @override
  Future<AppUpdateInstallResult> installAppUpdate(
    String filePath,
    String manifestJson,
    String manifestSigHex,
  ) {
    _calls += 1;
    if (_calls == 1) {
      started.complete();
      return _firstResult.future;
    }
    return Future.value(
      nextResult ?? AppUpdateInstallResult(status: 'installed', message: 'ok'),
    );
  }
}
