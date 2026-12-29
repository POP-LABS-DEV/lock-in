import 'dart:io';
import 'dart:typed_data';

/// Generates a deterministic 24x24 RGBA PNG simulating a crisp rounded-style
/// Android app launcher icon for Widgetbook & Alchemist golden renders.
Uint8List mockAppIconPng({
  required int bgR,
  required int bgG,
  required int bgB,
  int fgR = 255,
  int fgG = 255,
  int fgB = 255,
  String shape = 'play',
}) {
  const w = 24;
  const h = 24;
  final raw = BytesBuilder(copy: false);
  for (var y = 0; y < h; y++) {
    raw.addByte(0); // filter type 0 (None)
    final t = y / (h - 1);
    for (var x = 0; x < w; x++) {
      final glyph = _inGlyph(x, y, shape);
      if (glyph) {
        raw.addByte(fgR);
        raw.addByte(fgG);
        raw.addByte(fgB);
        raw.addByte(255);
      } else {
        // Subtle vertical luminance gradient for depth.
        final shade = 1.06 - t * 0.16;
        raw.addByte((bgR * shade).round().clamp(0, 255));
        raw.addByte((bgG * shade).round().clamp(0, 255));
        raw.addByte((bgB * shade).round().clamp(0, 255));
        raw.addByte(255);
      }
    }
  }

  final compressed = ZLibCodec().encode(raw.toBytes());
  final out = BytesBuilder(copy: false);
  // PNG signature.
  out.add(const [137, 80, 78, 71, 13, 10, 26, 10]);

  final ihdr = ByteData(13)
    ..setUint32(0, w)
    ..setUint32(4, h)
    ..setUint8(8, 8) // bit depth
    ..setUint8(9, 6) // RGBA
    ..setUint8(10, 0)
    ..setUint8(11, 0)
    ..setUint8(12, 0);
  _writeChunk(out, 'IHDR', ihdr.buffer.asUint8List());
  _writeChunk(out, 'IDAT', compressed);
  _writeChunk(out, 'IEND', const []);
  return out.toBytes();
}

bool _inGlyph(int x, int y, String shape) {
  switch (shape) {
    case 'play':
      // Right-pointing play triangle centered in 24x24.
      if (x < 9 || x > 16 || y < 7 || y > 16) return false;
      final dy = (y - 11.5).abs();
      return dy <= (16 - x) * 0.65;
    case 'circle':
      final dx = x - 11.5;
      final dy = y - 11.5;
      final d2 = dx * dx + dy * dy;
      return d2 <= 28 && d2 >= 7;
    case 'cross':
      final a = (x - y).abs() <= 1 && x >= 7 && x <= 16;
      final b = (x + y - 23).abs() <= 1 && x >= 7 && x <= 16;
      return a || b;
    case 'chat':
      return x >= 6 &&
          x <= 17 &&
          y >= 7 &&
          y <= 15 &&
          !(x >= 9 && x <= 14 && y >= 10 && y <= 12);
    case 'square':
      return (x >= 7 && x <= 16 && (y == 7 || y == 16)) ||
          (y >= 7 && y <= 16 && (x == 7 || x == 16)) ||
          (x >= 10 && x <= 13 && y >= 10 && y <= 13);
    default:
      final dx = x - 11.5;
      final dy = y - 11.5;
      return dx * dx + dy * dy <= 22;
  }
}

void _writeChunk(BytesBuilder out, String type, List<int> data) {
  final len = ByteData(4)..setUint32(0, data.length);
  out.add(len.buffer.asUint8List());
  final typeBytes = type.codeUnits;
  out.add(typeBytes);
  out.add(data);
  final crc = _crc32([...typeBytes, ...data]);
  final crcBuf = ByteData(4)..setUint32(0, crc);
  out.add(crcBuf.buffer.asUint8List());
}

int _crc32(List<int> bytes) {
  var crc = 0xFFFFFFFF;
  for (final byte in bytes) {
    crc ^= byte;
    for (var i = 0; i < 8; i++) {
      crc = (crc & 1) != 0 ? (crc >>> 1) ^ 0xEDB88320 : crc >>> 1;
    }
  }
  return (crc ^ 0xFFFFFFFF) & 0xFFFFFFFF;
}
