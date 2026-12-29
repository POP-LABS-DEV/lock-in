import 'dart:io';
import 'dart:typed_data';

import 'package:flutter_test/flutter_test.dart';
import 'package:lockin/rules/site_favicon_cache.dart';

// Minimal valid 1x1 PNG bytes.
final _samplePng = Uint8List.fromList(const [
  0x89,
  0x50,
  0x4E,
  0x47,
  0x0D,
  0x0A,
  0x1A,
  0x0A,
  0x00,
  0x00,
  0x00,
  0x0D,
  0x49,
  0x48,
  0x44,
  0x52,
  0x00,
  0x00,
  0x00,
  0x01,
  0x00,
  0x00,
  0x00,
  0x01,
  0x08,
  0x06,
  0x00,
  0x00,
  0x00,
  0x1F,
  0x15,
  0xC4,
  0x89,
  0x00,
  0x00,
  0x00,
  0x0A,
  0x49,
  0x44,
  0x41,
  0x54,
  0x78,
  0x9C,
  0x63,
  0x00,
  0x01,
  0x00,
  0x00,
  0x05,
  0x00,
  0x01,
  0x0D,
  0x0A,
  0x2D,
  0xB4,
  0x00,
  0x00,
  0x00,
  0x00,
  0x49,
  0x45,
  0x4E,
  0x44,
  0xAE,
  0x42,
  0x60,
  0x82,
]);

Uint8List _wrapPngInIco(Uint8List png) {
  final out = BytesBuilder();
  final header = ByteData(6)
    ..setUint16(0, 0, Endian.little)
    ..setUint16(2, 1, Endian.little)
    ..setUint16(4, 1, Endian.little);
  out.add(header.buffer.asUint8List());
  final entry = ByteData(16)
    ..setUint8(0, 16)
    ..setUint8(1, 16)
    ..setUint8(2, 0)
    ..setUint8(3, 0)
    ..setUint16(4, 1, Endian.little)
    ..setUint16(6, 32, Endian.little)
    ..setUint32(8, png.length, Endian.little)
    ..setUint32(12, 22, Endian.little);
  out.add(entry.buffer.asUint8List());
  out.add(png);
  return out.takeBytes();
}

Uint8List _make1x1Dib32Ico() {
  // 1x1 32-bit BGRA BMP-in-ICO (height = 2 in BITMAPINFOHEADER for XOR+AND).
  final dib = ByteData(40 + 4 + 4)
    ..setUint32(0, 40, Endian.little)
    ..setInt32(4, 1, Endian.little)
    ..setInt32(8, 2, Endian.little)
    ..setUint16(12, 1, Endian.little)
    ..setUint16(14, 32, Endian.little)
    ..setUint32(16, 0, Endian.little)
    ..setUint8(40, 0x10) // B
    ..setUint8(41, 0x20) // G
    ..setUint8(42, 0x30) // R
    ..setUint8(43, 0xFF); // A
  final dibBytes = dib.buffer.asUint8List();
  final out = BytesBuilder();
  final header = ByteData(6)
    ..setUint16(0, 0, Endian.little)
    ..setUint16(2, 1, Endian.little)
    ..setUint16(4, 1, Endian.little);
  out.add(header.buffer.asUint8List());
  final entry = ByteData(16)
    ..setUint8(0, 1)
    ..setUint8(1, 1)
    ..setUint16(6, 32, Endian.little)
    ..setUint32(8, dibBytes.length, Endian.little)
    ..setUint32(12, 22, Endian.little);
  out.add(entry.buffer.asUint8List());
  out.add(dibBytes);
  return out.takeBytes();
}

void main() {
  test(
    'NSFW hosts are gated locally with zero relay or DDG network calls',
    () async {
      final tmp = await Directory.systemTemp.createTemp('lockin_favicon_nsfw_');
      addTearDown(() => tmp.delete(recursive: true));

      var relayCalls = 0;
      var ddgCalls = 0;
      final cache = SiteFaviconCache(
        cacheDirProvider: () async => tmp,
        ddgFetcher: (_) async {
          ddgCalls++;
          return _samplePng;
        },
      );

      // Heuristic NSFW domain
      final res1 = await cache.resolveHost(
        'pornhub.com',
        isNsfwHost: (_) async => false,
        fetchViaRelay: (_) async {
          relayCalls++;
          return _samplePng;
        },
      );
      expect(res1.status, SiteIconStatus.nsfw);

      // Non-obvious domain flagged by on-device porn.idx
      final res2 = await cache.resolveHost(
        'obscure-adult.example',
        isNsfwHost: (host) async => host == 'obscure-adult.example',
        fetchViaRelay: (_) async {
          relayCalls++;
          return _samplePng;
        },
      );
      expect(res2.status, SiteIconStatus.nsfw);
      expect(relayCalls, 0);
      expect(ddgCalls, 0);
    },
  );

  test('prefers relay when connected, falls back to DDG when relay unavailable, and caches on disk', () async {
    final tmp = await Directory.systemTemp.createTemp('lockin_favicon_net_');
    addTearDown(() => tmp.delete(recursive: true));

    var relayCalls = 0;
    var ddgCalls = 0;
    final cache = SiteFaviconCache(
      cacheDirProvider: () async => tmp,
      ddgFetcher: (host) async {
        ddgCalls++;
        return _wrapPngInIco(_samplePng);
      },
    );

    // 1. Relay returns icon -> DDG is NOT called
    final fromRelay = await cache.resolveHost(
      'chess.com',
      isNsfwHost: (_) async => false,
      fetchViaRelay: (_) async {
        relayCalls++;
        return _samplePng;
      },
    );
    expect(fromRelay.status, SiteIconStatus.ready);
    expect(fromRelay.bytes, _samplePng);
    expect(relayCalls, 1);
    expect(ddgCalls, 0);

    // 2. Relay disconnected (returns null) -> DDG fallback succeeds & unwraps ICO
    final fromDdg = await cache.resolveHost(
      'lichess.org',
      isNsfwHost: (_) async => false,
      fetchViaRelay: (_) async => null,
    );
    expect(fromDdg.status, SiteIconStatus.ready);
    expect(fromDdg.bytes, _samplePng);
    expect(ddgCalls, 1);

    // 3. Clearing memory still hits persistent disk cache (no extra network call)
    cache.clearMemory();
    final fromDisk = await cache.resolveHost(
      'lichess.org',
      isNsfwHost: (_) async => false,
      fetchViaRelay: (_) async {
        relayCalls++;
        return null;
      },
    );
    expect(fromDisk.status, SiteIconStatus.ready);
    expect(fromDisk.bytes, _samplePng);
    expect(relayCalls, 1);
    expect(ddgCalls, 1);
  });

  test(
    'reuses installed app icon for matching domain without network calls',
    () async {
      final tmp = await Directory.systemTemp.createTemp('lockin_favicon_app_');
      addTearDown(() => tmp.delete(recursive: true));

      var networkCalls = 0;
      final cache = SiteFaviconCache(
        cacheDirProvider: () async => tmp,
        ddgFetcher: (_) async {
          networkCalls++;
          return null;
        },
      );

      final res = await cache.resolveHost(
        'x.com',
        isNsfwHost: (_) async => false,
        fetchViaRelay: (_) async {
          networkCalls++;
          return null;
        },
        appIcons: {'com.twitter.android': _samplePng},
      );
      expect(res.status, SiteIconStatus.ready);
      expect(res.bytes, _samplePng);
      expect(networkCalls, 0);
    },
  );

  test(
    'normalizeFaviconToFlutterBytes converts 32-bit DIB ICO to valid PNG',
    () {
      final png = normalizeFaviconToFlutterBytes(_make1x1Dib32Ico());
      expect(png, isNotNull);
      expect(png!.sublist(0, 8), const [
        0x89,
        0x50,
        0x4E,
        0x47,
        0x0D,
        0x0A,
        0x1A,
        0x0A,
      ]);
    },
  );
}
