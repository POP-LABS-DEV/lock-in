import 'dart:ui' as ui;

import 'package:flutter/foundation.dart';
import 'package:flutter/material.dart';
import 'package:lockin_ui/lockin_ui.dart';

import '../deck_page.dart';

const _sentence = 'Instagram is blocked.\nUntil 7:00 am.';
const _future = 'Read the book.';

ImageProvider<Object>? _picture;

/// Opaque orange and teal squares. Ready on the first frame, so two pumps paint it.
ImageProvider<Object> momentPicture() {
  return _picture ??= _ReadyImage(_checker());
}

ui.Image _checker() {
  const size = 32.0;
  final recorder = ui.PictureRecorder();
  final canvas = ui.Canvas(recorder);
  const orange = ui.Color(0xFFE65100);
  const teal = ui.Color(0xFF009688);
  for (var y = 0.0; y < size; y += 8) {
    for (var x = 0.0; x < size; x += 8) {
      final paint = ui.Paint()
        ..color = ((x ~/ 8) + (y ~/ 8)).isEven ? orange : teal;
      canvas.drawRect(ui.Rect.fromLTWH(x, y, 8, 8), paint);
    }
  }
  return recorder.endRecording().toImageSync(size.toInt(), size.toInt());
}

class _ReadyImage extends ImageProvider<_ReadyImage> {
  const _ReadyImage(this.image);

  final ui.Image image;

  @override
  Future<_ReadyImage> obtainKey(ImageConfiguration configuration) {
    return SynchronousFuture<_ReadyImage>(this);
  }

  @override
  ImageStreamCompleter loadImage(_ReadyImage key, ImageDecoderCallback decode) {
    return OneFrameImageStreamCompleter(
      SynchronousFuture<ImageInfo>(ImageInfo(image: key.image.clone())),
    );
  }

  @override
  bool operator ==(Object other) =>
      other is _ReadyImage && identical(other.image, image);

  @override
  int get hashCode => identityHashCode(image);
}

BlockScreen momentHardBlock() {
  return BlockScreen(
    sentence: _sentence,
    futureYou: _future,
    choices: const [BlockChoice.goBack, BlockChoice.openMeant, BlockChoice.ask],
    onGoBack: galleryNoop,
    onOpen: galleryNoop,
    onAsk: galleryNoop,
  );
}

final momentDeck = <DeckPage>[
  DeckPage('moment_default', 'Block', (_) => momentHardBlock()),
  DeckPage(
    'moment_colors',
    'Block',
    (_) => const BlockScreen(
      sentence: _sentence,
      futureYou: _future,
      choices: [BlockChoice.goBack, BlockChoice.openMeant, BlockChoice.ask],
      fill: BlockFillColor(blockSolid),
    ),
  ),
  DeckPage(
    'moment_image',
    'Block',
    (_) => BlockScreen(
      sentence: _sentence,
      futureYou: _future,
      choices: const [
        BlockChoice.goBack,
        BlockChoice.openMeant,
        BlockChoice.ask,
      ],
      fill: BlockFillImage(momentPicture()),
      onGoBack: galleryNoop,
      onOpen: galleryNoop,
      onAsk: galleryNoop,
    ),
  ),
  DeckPage(
    'moment_theme',
    'Block',
    (_) => const BlockScreen(
      sentence: _sentence,
      futureYou: _future,
      choices: [BlockChoice.goBack, BlockChoice.openMeant, BlockChoice.ask],
      fill: BlockFillGradient([
        Color(0xFF1A237E),
        Color(0xFF283593),
        Color(0xFF37474F),
      ]),
    ),
  ),
  DeckPage(
    'moment_actions',
    'Block',
    (_) => const BlockScreen(
      sentence: _sentence,
      futureYou: _future,
      choices: [
        BlockChoice.goBack,
        BlockChoice.continueOn,
        BlockChoice.openMeant,
        BlockChoice.ask,
      ],
    ),
  ),
  DeckPage(
    'moment_details',
    'Block',
    (_) => BlockScreen(
      sentence: _sentence,
      futureYou: _future,
      message: 'Put the phone down.',
      clock: '9:41',
      stats: '4 blocks today · 38 min in this app',
      source: 'Night\nScreen · com.instagram.android',
      choices: const [
        BlockChoice.goBack,
        BlockChoice.openMeant,
        BlockChoice.ask,
      ],
      fill: BlockFillImage(momentPicture()),
      onGoBack: galleryNoop,
      onOpen: galleryNoop,
      onAsk: galleryNoop,
    ),
  ),
  DeckPage(
    'moment_editor',
    'Block screen',
    (nav) => BlockLookScreen(
      value: const BlockLookValue(
        kind: BlockLookKind.image,
        imageIds: ['img1', 'img2'],
        cycleSeconds: 15,
        message: 'Put the phone down.',
        showClock: true,
        showStats: true,
      ),
      messageController: _coverMessage,
      onBack: nav.onBack,
      onDefault: galleryNoop,
      onSolid: galleryNoop,
      onTheme: (_) {},
      onChooseImage: galleryNoop,
      onAddPhotos: galleryNoop,
      onRemoveImage: (_) {},
      onCycleSeconds: (_) {},
      onClock: (_) {},
      onStats: (_) {},
      onSource: (_) {},
    ),
    height: 1280,
  ),
];

final _coverMessage = TextEditingController(text: 'Put the phone down.');
