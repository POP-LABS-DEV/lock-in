import 'fakes/repo_fakes.dart';

import 'dart:typed_data';

import 'package:flutter_test/flutter_test.dart';
import 'package:lockin_proto/lockin_proto.dart';

void main() {
  test('applyWebConfig writes the web config and leaves the skin', () async {
    final repo = FakePolicyRepo()..bundle = _bundle().writeToBuffer();
    final config = WebConfig(
      readWebviewUrls: true,
      forceSafeSearch: true,
      youtubeRestrictedMode: true,
      linkOpen: LinkOpen(
        browser: LinkBrowserChoice.LINK_BROWSER_CHOICE_FIXED,
        browserAppId: 'org.mozilla.firefox',
        privateBrowsing: LinkPrivateChoice.LINK_PRIVATE_CHOICE_ON,
      ),
    );

    final result = await repo.applyWebConfig(config.writeToBuffer());

    expect(result.ok, isTrue);
    final saved = PolicyBundle.fromBuffer(repo.bundle);
    final decoded = saved.web;
    expect(decoded.readWebviewUrls, isTrue);
    expect(decoded.forceSafeSearch, isTrue);
    expect(decoded.youtubeRestrictedMode, isTrue);
    expect(
      decoded.linkOpen.browser,
      LinkBrowserChoice.LINK_BROWSER_CHOICE_FIXED,
    );
    expect(decoded.linkOpen.browserAppId, 'org.mozilla.firefox');
    expect(
      decoded.linkOpen.privateBrowsing,
      LinkPrivateChoice.LINK_PRIVATE_CHOICE_ON,
    );
    expect(
      saved.extensions.any((row) => row.manifest.id == 'lockin.builtin.web'),
      isFalse,
    );
    final skin = saved.extensions.firstWhere(
      (installed) => installed.manifest.id == 'lockin.phone.pixel_9',
    );
    expect(skin.config, [9]);
  });

  test(
    'applyWebConfig stores a config when no extension is installed',
    () async {
      final repo = FakePolicyRepo();
      final result = await repo.applyWebConfig(WebConfig().writeToBuffer());
      expect(result.ok, isTrue);
      final saved = PolicyBundle.fromBuffer(repo.bundle);
      expect(saved.hasWeb(), isTrue);
      expect(saved.extensions, isEmpty);
    },
  );
}

PolicyBundle _bundle() {
  return PolicyBundle(
    extensions: [
      InstalledExtension(
        enabled: true,
        manifest: ExtensionManifest(id: 'lockin.phone.pixel_9'),
        config: Uint8List.fromList([9]),
      ),
    ],
  );
}
