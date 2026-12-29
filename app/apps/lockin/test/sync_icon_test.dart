import 'dart:ui' as ui;

import 'package:flutter_test/flutter_test.dart';
import 'package:lockin/relay/sync_icon.dart';
import 'package:lockin_proto/lockin_proto.dart';

void main() {
  test(
    'icons under the cap pass through and oversize icons are dropped',
    () async {
      final small = await iconForSync(const [1, 2, 3, 4]);
      expect(small, const [1, 2, 3, 4]);

      final broken = await iconForSync(
        List<int>.filled(syncedIconMaxBytes + 8, 7),
      );
      expect(broken, isEmpty);

      final apps = [
        SyncedAppEntry(appId: 'keep', label: 'Keep', icon: const [1, 2]),
        SyncedAppEntry(
          appId: 'drop',
          label: 'Drop',
          icon: List<int>.filled(syncedIconMaxBytes + 1, 3),
        ),
      ];
      fitSyncedAppIcons(apps);
      expect(apps[0].icon, const [1, 2]);
      expect(apps[1].icon, isEmpty);
    },
  );

  test('a large launcher icon shrinks under the sync cap', () async {
    final recorder = ui.PictureRecorder();
    final canvas = ui.Canvas(recorder);
    var state = 0x12345678;
    for (var y = 0; y < 160; y++) {
      for (var x = 0; x < 160; x++) {
        state = (1664525 * state + 1013904223) & 0x7fffffff;
        canvas.drawRect(
          ui.Rect.fromLTWH(x.toDouble(), y.toDouble(), 1, 1),
          ui.Paint()
            ..color = ui.Color.fromARGB(
              255,
              state & 0xff,
              (state >> 8) & 0xff,
              (state >> 16) & 0xff,
            ),
        );
      }
    }
    final image = await recorder.endRecording().toImage(160, 160);
    final data = await image.toByteData(format: ui.ImageByteFormat.png);
    image.dispose();
    expect(data, isNotNull);
    final raw = data!.buffer.asUint8List();
    expect(raw.length, greaterThan(syncedIconMaxBytes));
    final shrunk = await iconForSync(raw);
    expect(shrunk, isNotEmpty);
    expect(shrunk.length, lessThanOrEqualTo(syncedIconMaxBytes));
    expect(shrunk.sublist(0, 8), const [137, 80, 78, 71, 13, 10, 26, 10]);
    final again = await iconForSync(raw);
    expect(again, shrunk);
  });
}
