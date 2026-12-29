import 'fakes/repo_fakes.dart';

import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lockin/data/providers.dart';
import 'package:lockin/settings/extension_catalog.dart';
import 'package:lockin/settings/extension_settings_page.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

void main() {
  testWidgets('no video installs Namida and can be turned off again', (
    tester,
  ) async {
    final policies = FakePolicyRepo()..bundle = PolicyBundle().writeToBuffer();
    await _pump(tester, policies);

    expect(
      find.text('Not installed. Turning a switch on installs it.'),
      findsOneWidget,
    );
    expect(find.text('Download Protection'), findsOneWidget);

    await tester.tap(find.byKey(const ValueKey('namida-no-video')));
    await tester.pump();
    await tester.pump();

    var row = _namida(policies);
    expect(row.enabled, isTrue);
    expect(NamidaInstall.fromBuffer(row.config).audioOnly, isTrue);
    expect(
      NamidaInstall.fromBuffer(row.config).downloadGuard,
      NamidaDownloadGuard.NAMIDA_DOWNLOAD_GUARD_AUDIO_ONLY,
    );

    await tester.tap(find.byKey(const ValueKey('namida-no-video')));
    await tester.pump();
    await tester.pump();

    row = _namida(policies);
    expect(NamidaInstall.fromBuffer(row.config).audioOnly, isFalse);
  });

  testWidgets('block all downloads keeps the no-video choice', (tester) async {
    final policies = FakePolicyRepo()
      ..bundle = PolicyBundle(
        extensions: [
          InstalledExtension(
            enabled: true,
            manifest: ExtensionManifest(id: namidaExtensionId),
            config: NamidaInstall(
              appId: namidaPackageId,
              audioOnly: true,
              deleteVideoDownloads: true,
              downloadGuard:
                  NamidaDownloadGuard.NAMIDA_DOWNLOAD_GUARD_AUDIO_ONLY,
            ).writeToBuffer(),
          ),
        ],
      ).writeToBuffer();
    await _pump(tester, policies);

    expect(
      find.text('Not installed. Turning a switch on installs it.'),
      findsNothing,
    );

    await tester.tap(find.byKey(const ValueKey('namida-block-all')));
    await tester.pump();
    await tester.pump();

    final saved = NamidaInstall.fromBuffer(_namida(policies).config);
    expect(saved.audioOnly, isTrue);
    expect(
      saved.downloadGuard,
      NamidaDownloadGuard.NAMIDA_DOWNLOAD_GUARD_BLOCK_ALL,
    );
    expect(saved.deleteVideoDownloads, isFalse);
  });
}

InstalledExtension _namida(FakePolicyRepo policies) {
  return PolicyBundle.fromBuffer(policies.bundle).extensions
      .firstWhere((row) => row.manifest.id == namidaExtensionId);
}

Future<void> _pump(WidgetTester tester, FakePolicyRepo policies) async {
  await tester.binding.setSurfaceSize(const Size(800, 1400));
  addTearDown(() => tester.binding.setSurfaceSize(null));
  await tester.pumpWidget(
    ProviderScope(
      overrides: [policyRepoProvider.overrideWithValue(policies)],
      child: MaterialApp(
        theme: LockinTheme.dark(),
        home: const ExtensionSettingsPage(),
      ),
    ),
  );
  await tester.pump();
  await tester.pump();
}
