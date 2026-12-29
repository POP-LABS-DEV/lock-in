import 'dart:io';

import 'package:flutter/painting.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lockin/settings/block_screen_page.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

void main() {
  test('a look keeps day start, notifications, and psychology', () {
    final current = LockinSettings(
      dayStartsMinute: 240,
      notifications: NotificationSettings(
        grantEnding: true,
        buddyRequests: true,
      ),
      psychology: PsychologySettings(futureYou: 'Read the book'),
      blockScreen: BlockScreenAppearance(themeId: 'slate'),
    );

    final solid = withBlockScreen(
      current,
      BlockScreenAppearance(
        style: BlockScreenStyle.BLOCK_SCREEN_STYLE_SOLID,
        colors: const [blockSolidArgb],
      ),
    );
    expect(solid.dayStartsMinute, 240);
    expect(solid.notifications.grantEnding, isTrue);
    expect(solid.notifications.buddyRequests, isTrue);
    expect(solid.psychology.futureYou, 'Read the book');
    expect(solid.blockScreen.style, BlockScreenStyle.BLOCK_SCREEN_STYLE_SOLID);
    expect(solid.blockScreen.colors, [blockSolidArgb]);
    expect(solid.blockScreen.themeId, isEmpty);
    expect(solid.blockScreen.imageId, isEmpty);

    final theme = withBlockScreen(
      solid,
      BlockScreenAppearance(themeId: 'calm_blue'),
    );
    expect(theme.dayStartsMinute, 240);
    expect(theme.psychology.futureYou, 'Read the book');
    expect(
      theme.blockScreen.style,
      BlockScreenStyle.BLOCK_SCREEN_STYLE_UNSPECIFIED,
    );
    expect(theme.blockScreen.colors, isEmpty);
    expect(theme.blockScreen.imageId, isEmpty);
    expect(theme.blockScreen.themeId, 'calm_blue');

    final image = withBlockScreen(
      theme,
      BlockScreenAppearance(
        style: BlockScreenStyle.BLOCK_SCREEN_STYLE_IMAGE,
        imageId: 'img1',
      ),
    );
    expect(image.notifications.grantEnding, isTrue);
    expect(image.blockScreen.imageId, 'img1');
    expect(image.blockScreen.themeId, isEmpty);
    expect(image.blockScreen.colors, isEmpty);

    final cleared = withBlockScreen(image, BlockScreenAppearance());
    expect(cleared.dayStartsMinute, 240);
    expect(cleared.psychology.futureYou, 'Read the book');
    expect(
      cleared.blockScreen.style,
      BlockScreenStyle.BLOCK_SCREEN_STYLE_UNSPECIFIED,
    );
    expect(cleared.blockScreen.themeId, isEmpty);
    expect(cleared.blockScreen.imageId, isEmpty);
    expect(lookValue(cleared.blockScreen).kind, BlockLookKind.fallback);
    expect(lookValue(theme.blockScreen).themeId, 'calm_blue');
  });

  test('a fill change keeps the line, the switches, and the photos', () {
    final current = BlockScreenAppearance(
      style: BlockScreenStyle.BLOCK_SCREEN_STYLE_IMAGE,
      imageId: 'img1',
      imageIds: const ['img1', 'img2'],
      cycleSeconds: 15,
      message: 'Put the phone down.',
      showClock: true,
      showStats: true,
      showSource: true,
    );
    final solid = withLook(
      current,
      BlockScreenAppearance(
        style: BlockScreenStyle.BLOCK_SCREEN_STYLE_SOLID,
        colors: const [blockSolidArgb],
      ),
    );
    expect(solid.style, BlockScreenStyle.BLOCK_SCREEN_STYLE_SOLID);
    expect(solid.imageId, isEmpty);
    expect(solid.imageIds, ['img1', 'img2']);
    expect(solid.message, 'Put the phone down.');
    expect(solid.showClock, isTrue);
    expect(solid.showSource, isTrue);
    expect(lookValue(solid).kind, BlockLookKind.solid);

    final photos = withPhotos(solid, solid.imageIds, cycleSeconds: 15);
    expect(photos.style, BlockScreenStyle.BLOCK_SCREEN_STYLE_IMAGE);
    expect(photos.imageId, 'img1');
    expect(photos.cycleSeconds, 15);
    expect(blockMessage('  hello  '), 'hello');
    expect(snapBlockCycle(14), 15);
    expect(nextBlockCycle(15), 30);
    expect(nextBlockCycle(60), 0);
  });

  test('the preview photo is the first file that exists on disk', () async {
    expect(blockScreenPreviewPhoto(''), isNull);
    expect(blockScreenPreviewPhoto('img1'), isNull);
    final missing =
        '/tmp/lockin-missing-block-photo-${DateTime.now().microsecondsSinceEpoch}.jpg';
    expect(blockScreenPreviewPhoto(missing), isNull);

    final dir = await Directory.systemTemp.createTemp('lockin-block-photo-');
    addTearDown(() => dir.delete(recursive: true));
    final file = File('${dir.path}/cover.jpg')..writeAsBytesSync([1, 2, 3]);
    final image = blockScreenPreviewPhoto(file.path);
    expect(image, isA<FileImage>());
    expect((image! as FileImage).file.path, file.path);
    expect(
      blockScreenPreviewPhoto(Uri.file(file.path).toString()),
      isA<FileImage>(),
    );
  });
}
