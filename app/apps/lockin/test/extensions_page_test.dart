import 'fakes/repo_fakes.dart';

import 'dart:io';

import 'package:flutter/material.dart';
import 'package:flutter/rendering.dart';
import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:go_router/go_router.dart';
import 'package:lockin/data/edit_result.dart';
import 'package:lockin/data/providers.dart';
import 'package:lockin/settings/extension_catalog.dart';
import 'package:lockin/settings/extensions_page.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

void main() {
  setUp(rootBundle.clear);

  testWidgets('builtins are hidden and a catalog pack can be installed', (
    tester,
  ) async {
    final policies = FakePolicyRepo()
      ..bundle = PolicyBundle(
        extensions: [
          _installed(
            'lockin.builtin.context',
            'Place',
            ExtensionOrigin.EXTENSION_ORIGIN_BUILTIN,
          ),
          _installed(
            'lockin.phone.pixel_9',
            'Pixel 9',
            ExtensionOrigin.EXTENSION_ORIGIN_BUILTIN,
          ),
        ],
      ).writeToBuffer();

    await _pump(tester, policies);

    expect(find.text('Place'), findsNothing);
    expect(find.text('Pixel 9'), findsNothing);
    expect(
      find.byKey(const ValueKey('remove-lockin.builtin.context')),
      findsNothing,
    );
    expect(
      find.byKey(const ValueKey('remove-lockin.phone.pixel_9')),
      findsNothing,
    );
    expect(
      find.byKey(const ValueKey('install-lockin.phone.pixel_9')),
      findsNothing,
    );
    expect(find.text('No Extensions Installed'), findsOneWidget);

    await _selectTab(tester, 'browse');
    expect(find.byKey(const ValueKey('category-browsers')), findsOneWidget);
    expect(find.byKey(const ValueKey('category-site_lists')), findsOneWidget);
    expect(find.byKey(const ValueKey('category-vision')), findsOneWidget);
    expect(find.byKey(const ValueKey('category-companions')), findsOneWidget);
    expect(
      find.byKey(const ValueKey('category-class-free-media')),
      findsNothing,
    );
    expect(find.text('Pixel 9'), findsNothing);

    await tester.enterText(find.byType(TextField), 'streaming');
    await tester.pump();
    expect(find.text('Streaming Sites'), findsOneWidget);
    expect(find.text('SITE LISTS'), findsOneWidget);
    expect(find.text('Ads'), findsNothing);
    await tester.enterText(find.byType(TextField), '');
    await tester.pump();

    await tester.enterText(find.byType(TextField), 'basic');
    await tester.pump();
    await tester.pump();
    expect(find.text('Basic'), findsOneWidget);

    await tester.tap(
      find.byKey(const ValueKey('install-lock-in.extension.list.basic')),
    );
    await tester.pump();
    await tester.pump();
    await tester.enterText(find.byType(TextField), '');
    await tester.pump();

    await _selectTab(tester, 'installed');
    await tester.pump();
    await tester.pump();
    expect(
      find.byKey(const ValueKey('remove-lock-in.extension.list.basic')),
      findsOneWidget,
    );
    expect(
      find.byKey(const ValueKey('install-lock-in.extension.list.basic')),
      findsNothing,
    );
    final stored = PolicyBundle.fromBuffer(policies.bundle);
    expect(
      stored.extensions.any(
        (row) => row.manifest.id == 'lock-in.extension.list.basic',
      ),
      isTrue,
    );
  });

  testWidgets('a full catalog shows Catalog Complete in Browse', (
    tester,
  ) async {
    final catalogIds = [
      for (final entry in catalogEntries(
        File('assets/extensions.json').readAsStringSync(),
      ))
        entry.manifest.id,
    ];
    final policies = FakePolicyRepo()
      ..bundle = PolicyBundle(
        extensions: [
          for (final id in catalogIds)
            _installed(id, id, ExtensionOrigin.EXTENSION_ORIGIN_USER),
        ],
      ).writeToBuffer();

    await _pump(tester, policies);
    await _selectTab(tester, 'browse');

    expect(find.text('Catalog Complete'), findsOneWidget);
    expect(find.text('Install'), findsNothing);
  });

  testWidgets('remove puts the pack back in the catalog', (tester) async {
    final policies = FakePolicyRepo()
      ..bundle = PolicyBundle(
        extensions: [
          _installed(
            'lockin.builtin.context',
            'Place',
            ExtensionOrigin.EXTENSION_ORIGIN_BUILTIN,
          ),
          _installed(
            'lock-in.extension.list.ads',
            'Ads',
            ExtensionOrigin.EXTENSION_ORIGIN_USER,
            kind: ExtensionClass.EXTENSION_CLASS_SITE_LIST,
          ),
        ],
      ).writeToBuffer();

    await _pump(tester, policies);

    expect(
      find.byKey(const ValueKey('remove-lockin.builtin.context')),
      findsNothing,
    );
    await tester.tap(
      find.byKey(const ValueKey('remove-lock-in.extension.list.ads')),
    );
    await tester.pump();
    expect(find.text('Remove Ads?'), findsOneWidget);

    await tester.tap(find.byKey(const ValueKey('confirm-remove')));
    await tester.pump();
    await tester.pump();

    expect(find.text('Remove Ads?'), findsNothing);
    await _selectTab(tester, 'browse');
    final siteListsChip = find.byKey(const ValueKey('category-site_lists'));
    await tester.ensureVisible(siteListsChip);
    await tester.tap(siteListsChip);
    await tester.pump();
    await _reveal(
      tester,
      find.byKey(const ValueKey('install-lock-in.extension.list.ads')),
    );
    expect(
      find.byKey(const ValueKey('install-lock-in.extension.list.ads')),
      findsOneWidget,
    );
    expect(
      find.byKey(const ValueKey('remove-lock-in.extension.list.ads')),
      findsNothing,
    );
    final stored = PolicyBundle.fromBuffer(policies.bundle);
    expect(
      stored.extensions.any(
        (row) => row.manifest.id == 'lock-in.extension.list.ads',
      ),
      isFalse,
    );
  });

  testWidgets(
    'adult screen check offers two distinct weights before download',
    (tester) async {
      final policies = FakePolicyRepo();
      await _pump(tester, policies);
      await _openAdult(tester);

      expect(find.text('Choose Model Weights'), findsOneWidget);
      expect(find.text('Freepik FP16'), findsOneWidget);
      expect(find.text('Freepik FP32'), findsOneWidget);
      expect(find.byKey(const ValueKey('precision-int8')), findsNothing);
      final download = tester.widget<FilledButton>(
        find.descendant(
          of: find.byKey(const ValueKey('adult-download')),
          matching: find.byType(FilledButton),
        ),
      );
      expect(download.onPressed, isNull);

      await tester.tap(find.byKey(const ValueKey('precision-fp16')));
      await tester.pump();
      await tester.tap(find.byKey(const ValueKey('adult-download')));
      await tester.pump();
      await tester.pump();

      await _selectTab(tester, 'installed');
      await tester.pump();
      expect(find.text('Freepik FP16'), findsOneWidget);
      expect(
        find.byKey(const ValueKey('install-lock-in.extension.vision.adult')),
        findsNothing,
      );
      final stored = PolicyBundle.fromBuffer(policies.bundle);
      final row = stored.extensions.last;
      expect(row.manifest.id, 'lock-in.extension.vision.adult');
      expect(AdultScreenInstall.fromBuffer(row.config).variant, 'fp16');
    },
  );

  testWidgets('a legacy int8 install displays as FP16 and can switch to FP32', (
    tester,
  ) async {
    const id = 'lock-in.extension.vision.adult';
    final policies = FakePolicyRepo()
      ..bundle = PolicyBundle(
        extensions: [
          _installed(
            id,
            'Adult Screen Check',
            ExtensionOrigin.EXTENSION_ORIGIN_USER,
            config: AdultScreenInstall(variant: 'int8').writeToBuffer(),
          ),
        ],
      ).writeToBuffer();
    await _pump(tester, policies);

    expect(find.text('Freepik FP16'), findsOneWidget);
    expect(find.text('Model Weights'), findsOneWidget);
    await tester.tap(find.byKey(const ValueKey('change-$id')));
    await tester.pump();
    expect(find.text('Change Model Weights'), findsOneWidget);
    expect(
      find.descendant(
        of: find.byKey(const ValueKey('precision-fp16')),
        matching: find.text('Installed'),
      ),
      findsOneWidget,
    );
    expect(
      AdultScreenInstall.fromBuffer(
        PolicyBundle.fromBuffer(policies.bundle).extensions.single.config,
      ).variant,
      'int8',
    );
    await tester.tap(find.byKey(const ValueKey('precision-fp32')));
    await tester.pump();
    await tester.tap(find.byKey(const ValueKey('adult-download')));
    await tester.pump();
    await tester.pump();
    expect(find.text('Freepik FP32'), findsOneWidget);
    expect(
      AdultScreenInstall.fromBuffer(
        PolicyBundle.fromBuffer(policies.bundle).extensions.single.config,
      ).variant,
      'fp32',
    );
  });

  testWidgets('a refused adult download stays under Browse', (tester) async {
    final policies = _RefuseAdult();
    await _pump(tester, policies);
    await _openAdult(tester);
    await tester.tap(find.byKey(const ValueKey('precision-fp32')));
    await tester.pump();
    await tester.tap(find.byKey(const ValueKey('adult-download')));
    await tester.pump();
    await tester.pump();

    expect(find.text('Could not verify the Freepik weights.'), findsOneWidget);
    expect(
      find.byKey(const ValueKey('install-lock-in.extension.vision.adult')),
      findsOneWidget,
    );
    expect(PolicyBundle.fromBuffer(policies.bundle).extensions, isEmpty);
  });

  test('groups, locks, and icons follow the catalog ids', () {
    expect(
      extensionKind(
        const ExtensionRow(
          id: 'lock-in.extension.list.streaming-sites',
          name: 'Streaming Sites',
          version: '1',
          origin: 'Yours',
          classLabel: 'Site list',
        ),
      )?.id,
      ExtensionKind.siteLists.id,
    );
    expect(
      extensionKind(
        const ExtensionRow(
          id: 'lock-in.extension.vision.adult',
          name: 'Adult screen check',
          version: '1',
          origin: 'Yours',
          classLabel: 'App',
        ),
      )?.id,
      ExtensionKind.vision.id,
    );
    expect(
      extensionKind(
        const ExtensionRow(
          id: 'lockin.phone.pixel_9',
          name: 'Pixel 9',
          version: '1',
          origin: 'Yours',
        ),
      ),
      isNull,
    );
    expect(
      extensionKind(
        const ExtensionRow(
          id: 'com.example.habits',
          name: 'Habits',
          version: '1',
          origin: 'Third-party',
          classLabel: 'External companion',
        ),
      )?.id,
      ExtensionKind.companions.id,
    );
    expect(
      extensionKind(
        const ExtensionRow(
          id: 'lock-in.extension.health_connect',
          name: 'Health Connect',
          version: '1',
          origin: 'Yours',
          classLabel: 'App',
        ),
      )?.id,
      ExtensionKind.companions.id,
    );
    expect(
      extensionKind(
        const ExtensionRow(
          id: 'lockin.user.scheduler',
          name: 'Scheduler',
          version: '1',
          origin: 'Yours',
          classLabel: 'Scheduler',
        ),
      )?.id,
      'class-scheduler',
    );
    expect(
      extensionIcon('lockin.user.browser.firefox'),
      Icons.local_fire_department,
    );
    expect(extensionIcon('lockin.phone.pixel_9'), Icons.smartphone_outlined);
  });

  testWidgets('search filters and tapping a row opens the detail sheet', (
    tester,
  ) async {
    await _pump(tester, FakePolicyRepo());
    await tester.enterText(find.byType(TextField), 'starter protection');
    await tester.pump();

    expect(find.text('Basic'), findsOneWidget);
    expect(find.text('Firefox'), findsNothing);
    await tester.tap(
      find.byKey(const ValueKey('site-list-row-lock-in.extension.list.basic')),
    );
    await tester.pump();
    expect(
      find.byKey(const ValueKey('detail-sheet-lock-in.extension.list.basic')),
      findsOneWidget,
    );
    expect(find.text('Starter protection list.'), findsWidgets);
    expect(find.text('Install Extension'), findsOneWidget);
  });

  testWidgets('an extra class gets its own category chip', (tester) async {
    await tester.pumpWidget(
      MaterialApp(
        theme: LockinTheme.dark(),
        home: const ExtensionsScreen(
          desk: ExtensionDesk.browse,
          available: [
            ExtensionRow(
              id: 'lockin.user.scheduler',
              name: 'Scheduler',
              version: '1',
              origin: 'Yours',
              classLabel: 'Scheduler',
            ),
          ],
        ),
      ),
    );
    await tester.pump();
    expect(
      find.byKey(const ValueKey('category-class-scheduler')),
      findsOneWidget,
    );
    expect(find.byKey(const ValueKey('category-apps')), findsNothing);
  });

  testWidgets('the browser walk switch saves the walk choice', (tester) async {
    final policies = FakePolicyRepo()
      ..bundle = PolicyBundle(
        extensions: [
          _installed(
            'lockin.user.browser.firefox',
            'Firefox',
            ExtensionOrigin.EXTENSION_ORIGIN_USER,
            kind: ExtensionClass.EXTENSION_CLASS_BROWSER,
            config: ExtensionPack(
              choices: [ExtensionChoice(key: 'walk', label: 'URL walk')],
            ).writeToBuffer(),
          ),
        ],
      ).writeToBuffer();

    await _pump(tester, policies);
    final switcher = tester.widget<Switch>(
      find.descendant(
        of: find.byKey(const ValueKey('walk-lockin.user.browser.firefox')),
        matching: find.byType(Switch),
      ),
    );
    expect(switcher.value, isTrue);
    expect(find.byIcon(Icons.local_fire_department), findsOneWidget);

    await tester.tap(
      find.byKey(const ValueKey('walk-lockin.user.browser.firefox')),
    );
    await tester.pump();
    await tester.pump();

    final stored = PolicyBundle.fromBuffer(policies.bundle);
    final row = stored.extensions.firstWhere(
      (item) => item.manifest.id == 'lockin.user.browser.firefox',
    );
    expect(
      ExtensionPack.fromBuffer(row.config).choices
          .any((choice) => choice.key == 'walk'),
      isFalse,
    );
  });

  testWidgets('namida toggle saves block-all download guard', (tester) async {
    final policies = FakePolicyRepo()
      ..bundle = PolicyBundle(
        extensions: [
          _installed(
            'lock-in.extension.com.msob7y.namida',
            'Namida',
            ExtensionOrigin.EXTENSION_ORIGIN_USER,
            kind: ExtensionClass.EXTENSION_CLASS_APP,
            config: NamidaInstall(
              appId: 'com.msob7y.namida',
              audioOnly: true,
              deleteVideoDownloads: true,
              downloadGuard:
                  NamidaDownloadGuard.NAMIDA_DOWNLOAD_GUARD_AUDIO_ONLY,
            ).writeToBuffer(),
          ),
        ],
      ).writeToBuffer();

    await _pump(tester, policies);
    expect(find.text('No Video'), findsOneWidget);

    await tester.tap(
      find.byKey(
        const ValueKey('namida-block-lock-in.extension.com.msob7y.namida'),
      ),
    );
    await tester.pump();
    await tester.pump();

    final stored = PolicyBundle.fromBuffer(policies.bundle);
    final row = stored.extensions.firstWhere(
      (item) => item.manifest.id == 'lock-in.extension.com.msob7y.namida',
    );
    final saved = NamidaInstall.fromBuffer(row.config);
    expect(
      saved.downloadGuard,
      NamidaDownloadGuard.NAMIDA_DOWNLOAD_GUARD_BLOCK_ALL,
    );
    expect(saved.audioOnly, isTrue);
  });

  testWidgets(
    'installing Namida defaults to audio-only so YouTube allowlist holds',
    (tester) async {
      final policies = FakePolicyRepo();
      await _pump(tester, policies);

      await _selectTab(tester, 'browse');
      await tester.tap(find.byKey(const ValueKey('category-companions')));
      await tester.pump();
      final installBtn = find.byKey(
        const ValueKey('install-lock-in.extension.com.msob7y.namida'),
      );
      await _reveal(tester, installBtn);
      await tester.tap(installBtn);
      await tester.pump();
      await tester.pump();

      final stored = PolicyBundle.fromBuffer(policies.bundle);
      final row = stored.extensions.firstWhere(
        (item) => item.manifest.id == 'lock-in.extension.com.msob7y.namida',
      );
      final saved = NamidaInstall.fromBuffer(row.config);
      expect(saved.audioOnly, isTrue);
      expect(
        saved.downloadGuard,
        NamidaDownloadGuard.NAMIDA_DOWNLOAD_GUARD_AUDIO_ONLY,
      );
    },
  );

  testWidgets('companion settings button routes to its settings screen', (
    tester,
  ) async {
    final policies = FakePolicyRepo()
      ..bundle = PolicyBundle(
        extensions: [
          _installed(
            'lock-in.extension.driving',
            'Driving',
            ExtensionOrigin.EXTENSION_ORIGIN_USER,
            kind: ExtensionClass.EXTENSION_CLASS_APP,
          ),
        ],
      ).writeToBuffer();

    final router = GoRouter(
      initialLocation: '/settings/extensions',
      routes: [
        GoRoute(
          path: '/settings/extensions',
          builder: (context, state) => const ExtensionsPage(),
        ),
        GoRoute(
          path: '/settings/driving',
          builder: (context, state) =>
              const Scaffold(body: Text('Driving Settings Stub')),
        ),
      ],
    );

    tester.view.devicePixelRatio = 1;
    tester.view.physicalSize = const Size(800, 1600);
    await tester.pumpWidget(
      ProviderScope(
        overrides: [policyRepoProvider.overrideWithValue(policies)],
        child: MaterialApp.router(
          theme: LockinTheme.dark(),
          routerConfig: router,
        ),
      ),
    );
    await tester.pump();
    await tester.pump();

    await tester.tap(
      find.byKey(const ValueKey('settings-lock-in.extension.driving')),
    );
    await tester.pumpAndSettle();

    expect(find.text('Driving Settings Stub'), findsOneWidget);
  });

  testWidgets(
    'WIP extensions show a WIP badge and warning banner on inspection',
    (tester) async {
      final policies = FakePolicyRepo()
        ..bundle = PolicyBundle().writeToBuffer();
      await _pump(tester, policies);

      await _selectTab(tester, 'browse');
      final igCard = find.byKey(
        const ValueKey('extension-card-lock-in.extension.social.instagram'),
      );
      await _reveal(tester, igCard);
      expect(
        find.descendant(of: igCard, matching: find.text('WIP')),
        findsOneWidget,
      );

      await tester.tap(igCard);
      await tester.pump();
      expect(
        find.textContaining('Most likely will not work as expected'),
        findsOneWidget,
      );
    },
  );
}

class _RefuseAdult extends FakePolicyRepo {
  @override
  Future<EditResult> installExtension(
    Uint8List manifest,
    Uint8List config,
  ) async {
    return const EditResult.refused('Could not verify the Freepik weights.');
  }
}

InstalledExtension _installed(
  String id,
  String name,
  ExtensionOrigin origin, {
  ExtensionClass kind = ExtensionClass.EXTENSION_CLASS_UNSPECIFIED,
  List<int> config = const [],
}) {
  return InstalledExtension(
    enabled: true,
    manifest: ExtensionManifest(
      id: id,
      version: '1',
      displayName: name,
      origin: origin,
      extensionClass: kind,
    ),
    config: config,
  );
}

Future<void> _openAdult(WidgetTester tester) async {
  await _selectTab(tester, 'browse');
  await tester.tap(find.byKey(const ValueKey('category-vision')));
  await tester.pump();
  final install = find.byKey(
    const ValueKey('install-lock-in.extension.vision.adult'),
  );
  await _reveal(tester, install);
  await tester.tap(install);
  await tester.pump();
}

Future<void> _selectTab(WidgetTester tester, String id) async {
  await tester.tap(find.byKey(ValueKey('tab-$id')));
  await tester.pump();
}

Future<void> _reveal(WidgetTester tester, Finder target) async {
  final list = find.byType(Scrollable).last;
  if (target.evaluate().isEmpty) {
    await tester.scrollUntilVisible(target, 400, scrollable: list);
    await tester.pump();
  }
  final object = tester.renderObject(target);
  final revealed = RenderAbstractViewport.of(object)
      .getOffsetToReveal(object, 0.1);
  final position = Scrollable.of(tester.element(target)).position;
  position.jumpTo(
    revealed.offset
        .clamp(position.minScrollExtent, position.maxScrollExtent)
        .toDouble(),
  );
  await tester.pump();
}

Future<void> _pump(WidgetTester tester, FakePolicyRepo policies) async {
  tester.view.devicePixelRatio = 1;
  tester.view.physicalSize = const Size(800, 1600);
  await tester.pumpWidget(
    ProviderScope(
      overrides: [policyRepoProvider.overrideWithValue(policies)],
      child: MaterialApp(
        theme: LockinTheme.dark(),
        home: const ExtensionsPage(),
      ),
    ),
  );
  await tester.pump();
  await tester.pump();
}
