import 'fakes/repo_fakes.dart';

import 'package:flutter/material.dart' hide Flow;
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lockin/data/providers.dart';
import 'package:lockin/settings/browsers_page.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

void main() {
  testWidgets(
    'browsers and links saves web config with browser choice and private mode',
    (tester) async {
      final policies = FakePolicyRepo()..bundle = _bundle().writeToBuffer();
      final devices = FakeDeviceRepo()
        ..apps = InstalledApps(
          apps: [
            InstalledApp(packageName: 'org.mozilla.firefox'),
            InstalledApp(packageName: 'com.android.chrome'),
          ],
        ).writeToBuffer();
      await _pump(tester, policies, devices);

      await tester.tap(find.text('Fixed'));
      await tester.pumpAndSettle();
      // Browser picker shows Firefox and Chrome as _BrowserPick widgets
      // Just find the first Firefox and Chrome texts (they appear in the picker)
      final firefoxWidgets = find.text('Firefox');
      final chromeWidgets = find.text('Chrome');
      expect(firefoxWidgets, findsAtLeast(1));
      expect(chromeWidgets, findsAtLeast(1));
      await tester.tap(firefoxWidgets.first);
      await tester.pumpAndSettle();
      await tester.tap(find.text('Ask'));
      await tester.pumpAndSettle();

      final saved = _saved(policies);
      expect(saved.readWebviewUrls, isTrue);
      expect(saved.lists.single.id, 'kept');
      expect(saved.fmhy.url, contains('video.md'));
      expect(
        saved.linkOpen.browser,
        LinkBrowserChoice.LINK_BROWSER_CHOICE_FIXED,
      );
      expect(saved.linkOpen.browserAppId, 'org.mozilla.firefox');
      expect(
        saved.linkOpen.privateBrowsing,
        LinkPrivateChoice.LINK_PRIVATE_CHOICE_ASK,
      );

      await _toggle(tester, 'Force Safe Search');
      expect(_saved(policies).forceSafeSearch, isTrue);
      await _toggle(tester, 'YouTube Restricted Mode');
      expect(_saved(policies).youtubeRestrictedMode, isTrue);
      await _toggle(tester, 'YouTube Restricted Mode');
      expect(_saved(policies).youtubeRestrictedMode, isFalse);

      await _toggle(tester, 'Block browsers without the extension');
      expect(_extensionEnabled(policies), isTrue);
      await _toggle(tester, 'Block browsers without the extension');
      await tester.tap(find.textContaining('Turn Off'));
      await tester.pumpAndSettle();
      expect(_extensionEnabled(policies), isFalse);

      // Android Chrome is marked Unsupported instead of Not connected.
      expect(find.text('Unsupported'), findsOneWidget);
      expect(
        find.text('Does not support extensions on Android.'),
        findsOneWidget,
      );

      // Supported Browsers info row opens the modal listing supported & unsupported browsers.
      final infoRow = find.text('Supported Browsers');
      expect(infoRow, findsOneWidget);
      await tester.ensureVisible(infoRow);
      await tester.tap(infoRow);
      await tester.pumpAndSettle();
      expect(find.text('FULL EXTENSION SUPPORT'), findsOneWidget);
      expect(find.text('NOT SUPPORTED'), findsOneWidget);
      expect(find.text('Kiwi Browser'), findsOneWidget);
    },
  );
}

Future<void> _toggle(WidgetTester tester, String title) async {
  final row = find.widgetWithText(SettingsRow, title);
  await tester.tap(find.descendant(of: row, matching: find.byType(Switch)));
  await tester.pumpAndSettle();
}

WebConfig _saved(FakePolicyRepo repo) {
  return PolicyBundle.fromBuffer(repo.bundle).web;
}

bool _extensionEnabled(FakePolicyRepo repo) {
  return PolicyBundle.fromBuffer(repo.bundle).flows
      .any((flow) => flow.id == 'browser-extension' && flow.enabled);
}

PolicyBundle _bundle() {
  return PolicyBundle(
    flows: [
      Flow(id: 'browser-extension', enabled: false, title: 'Browser extension'),
    ],
    web: WebConfig(
      readWebviewUrls: true,
      lists: [BlocklistSubscription(id: 'kept')],
      fmhy: FreeMediaSync(
        id: 'fmhy',
        url: 'https://raw.githubusercontent.com/fmhy/edit/main/docs/video.md',
      ),
    ),
  );
}

Future<void> _pump(
  WidgetTester tester,
  FakePolicyRepo policies,
  FakeDeviceRepo devices,
) async {
  await tester.binding.setSurfaceSize(const Size(800, 1600));
  addTearDown(() => tester.binding.setSurfaceSize(null));
  await tester.pumpWidget(
    ProviderScope(
      overrides: [
        policyRepoProvider.overrideWithValue(policies),
        deviceRepoProvider.overrideWithValue(devices),
      ],
      child: MaterialApp(
        theme: LockinTheme.dark(),
        home: const BrowsersLinksPage(),
      ),
    ),
  );
  await tester.pumpAndSettle();
}
