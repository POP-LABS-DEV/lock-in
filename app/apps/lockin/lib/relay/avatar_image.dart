import 'dart:math' as math;
import 'dart:typed_data';
import 'dart:ui' as ui;

import 'package:crypto/crypto.dart';

/// Maximum synced profile avatar size (48 KiB, matching Rust `SYNCED_AVATAR_MAX`).
const syncedAvatarMaxBytes = 48 * 1024;

/// Center-crops any supported image (PNG, JPEG, WebP) to a square and scales down
/// until the encoded PNG fits within [syncedAvatarMaxBytes].
Future<({Uint8List bytes, String sha256Hex})> avatarForSync(
  List<int> raw,
) async {
  if (raw.isEmpty) return (bytes: Uint8List(0), sha256Hex: '');
  final source = raw is Uint8List ? raw : Uint8List.fromList(raw);
  final codec = await ui.instantiateImageCodec(source);
  final frame = await codec.getNextFrame();
  final src = frame.image;
  codec.dispose();
  try {
    final side = math.min(src.width, src.height).toDouble();
    final srcRect = ui.Rect.fromLTWH(
      (src.width - side) / 2,
      (src.height - side) / 2,
      side,
      side,
    );
    for (final edge in const [192, 128, 96, 64]) {
      final recorder = ui.PictureRecorder();
      final canvas = ui.Canvas(recorder);
      final dstRect = ui.Rect.fromLTWH(0, 0, edge.toDouble(), edge.toDouble());
      canvas.drawImageRect(
        src,
        srcRect,
        dstRect,
        ui.Paint()..filterQuality = ui.FilterQuality.medium,
      );
      final picture = recorder.endRecording();
      final rendered = await picture.toImage(edge, edge);
      picture.dispose();
      final byteData = await rendered.toByteData(
        format: ui.ImageByteFormat.png,
      );
      rendered.dispose();
      if (byteData == null) continue;
      final png = byteData.buffer.asUint8List();
      if (png.length <= syncedAvatarMaxBytes) {
        return (bytes: png, sha256Hex: sha256.convert(png).toString());
      }
    }
    throw StateError('Avatar image could not be compressed under 48 KiB.');
  } finally {
    src.dispose();
  }
}
