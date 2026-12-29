import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:lockin/relay/author_link.dart';
import 'package:lockin/rules/classify_watch.dart';

import 'support/local_relay.dart';

void main() {
  test('a held app is classified without a buddy partnership', () async {
    final relay = await startRelay();
    AuthorProcess? author;
    AuthorLink? link;
    final directory = await Directory.systemTemp.createTemp(
      'lockin-author-link-',
    );
    try {
      author = await AuthorProcess.start(relay.relayPubkeyFile);
      link = await AuthorLink.open(
        directory: directory.path,
        addresses: ['127.0.0.1:${relay.port}'],
        authorAddress: '127.0.0.1:${author.port}',
      );
      expect(link, isNotNull);
      final opened = link!;
      final partners = await opened.client.listPartnerships(
        opened.session.token,
      );
      expect(partners, isEmpty);
      await author.allow(opened.session.deviceId);

      String? appliedId;
      List<String>? applied;
      var blocked = true;
      await classifyHeldApp(
        link: opened,
        appId: 'com.google.android.calculator',
        label: 'Calculator',
        apply: (appId, categories, block, serviceIds) async {
          appliedId = appId;
          applied = categories;
          blocked = block;
          expect(serviceIds, isEmpty);
        },
      );
      expect(appliedId, 'com.google.android.calculator');
      expect(applied, ['tools']);
      expect(blocked, isFalse);
    } finally {
      await link?.close();
      await author?.close();
      await relay.close();
      if (directory.existsSync()) {
        await directory.delete(recursive: true);
      }
    }
  }, timeout: const Timeout(Duration(minutes: 2)));
}
