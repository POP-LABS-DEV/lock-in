import 'dart:async';
import 'dart:convert';
import 'dart:io';
import 'dart:typed_data';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:lockin_enforcer/lockin_enforcer.dart';
import 'package:lockin_ui/lockin_ui.dart';
import 'package:path_provider/path_provider.dart';

import '../buddy/buddy_provider.dart';
import '../buddy/session.dart';
import '../enforcer_provider.dart';
import 'cross_device_apps.dart';

enum SiteIconStatus { ready, nsfw, unavailable }

class SiteIconResult {
  const SiteIconResult._(this.status, [this.bytes]);

  const SiteIconResult.ready(Uint8List bytes)
    : this._(SiteIconStatus.ready, bytes);
  const SiteIconResult.nsfw() : this._(SiteIconStatus.nsfw);
  const SiteIconResult.unavailable() : this._(SiteIconStatus.unavailable);

  final SiteIconStatus status;
  final Uint8List? bytes;
}

typedef HostNsfwChecker = Future<bool> Function(String host);
typedef HostIconFetcher = Future<Uint8List?> Function(String host);

/// Safe website favicon resolver & local disk cache.
///
/// Resolution order for any website host:
/// 1. Local NSFW gate (`isSuspectedNsfwHostLocal` + native `porn.idx` check).
///    Suspected NSFW hosts ALWAYS return [SiteIconStatus.nsfw] with zero network traffic.
/// 2. Free local/synced app-icon reuse (`lookupAppIcon` + domain aliases).
/// 3. In-memory & local disk cache (`site_favicons/`).
/// 4. Connected Lock-In relay (`CatalogService.GetSiteFavicon`) when available,
///    falling back to DuckDuckGo (`icons.duckduckgo.com/ip3/<host>.ico`) when the
///    relay is disconnected or unsupported.
class SiteFaviconCache {
  SiteFaviconCache({
    Future<Directory?> Function()? cacheDirProvider,
    HostIconFetcher? ddgFetcher,
    DateTime Function()? now,
  }) : _cacheDirProvider = cacheDirProvider ?? _defaultCacheDir,
       _ddgFetcher = ddgFetcher ?? _fetchDuckDuckGo,
       _now = now ?? DateTime.now;

  static final SiteFaviconCache instance = SiteFaviconCache();

  static const _hitTtl = Duration(days: 14);
  static const _missTtl = Duration(hours: 12);
  static const _maxBytes = 64 * 1024;
  static const _maxConcurrent = 4;

  final Future<Directory?> Function() _cacheDirProvider;
  final HostIconFetcher _ddgFetcher;
  final DateTime Function() _now;

  final Map<String, ({SiteIconResult result, DateTime at})> _mem = {};
  final Map<String, Future<SiteIconResult>> _inFlight = {};

  /// Clears in-memory cache (for tests).
  void clearMemory() {
    _mem.clear();
    _inFlight.clear();
  }

  /// Resolves one website host safely.
  Future<SiteIconResult> resolveHost(
    String rawHost, {
    required HostNsfwChecker isNsfwHost,
    required HostIconFetcher fetchViaRelay,
    Map<String, Uint8List> appIcons = const {},
    bool forceNsfw = false,
  }) async {
    if (forceNsfw || isSuspectedNsfwHostLocal(rawHost)) {
      return const SiteIconResult.nsfw();
    }
    final host = normalizeWebsiteHost(rawHost);
    if (host == null) return const SiteIconResult.unavailable();

    // Local on-device adult blocklist gate (zero network).
    var nativeNsfw = false;
    try {
      nativeNsfw = await isNsfwHost(host);
    } catch (_) {
      nativeNsfw = false;
    }
    if (nativeNsfw) {
      _mem[host] = (result: const SiteIconResult.nsfw(), at: _now());
      return const SiteIconResult.nsfw();
    }

    // Reuse installed/synced app icon when available (e.g. instagram.com -> Instagram).
    final appIcon = lookupAppIcon(appIcons, host);
    if (appIcon != null && appIcon.isNotEmpty) {
      return SiteIconResult.ready(appIcon);
    }

    final cached = _mem[host];
    if (cached != null) {
      final ttl = cached.result.status == SiteIconStatus.unavailable
          ? _missTtl
          : _hitTtl;
      if (_now().difference(cached.at) < ttl) {
        return cached.result;
      }
    }

    final pending = _inFlight[host];
    if (pending != null) return await pending;

    final future = _resolveNetworkOrDisk(host, fetchViaRelay);
    _inFlight[host] = future;
    try {
      final result = await future;
      _mem[host] = (result: result, at: _now());
      return result;
    } finally {
      unawaited(_inFlight.remove(host));
    }
  }

  /// Resolves a batch of website hosts with bounded concurrency.
  Future<({Map<String, Uint8List> icons, Set<String> nsfwHosts})> resolveAll(
    Iterable<String> rawHosts, {
    required HostNsfwChecker isNsfwHost,
    required HostIconFetcher fetchViaRelay,
    Map<String, Uint8List> appIcons = const {},
    Set<String> forceNsfwHosts = const {},
  }) async {
    final unique = <String>[];
    final seen = <String>{};
    for (final raw in rawHosts) {
      if (raw.isEmpty) continue;
      if (seen.add(raw)) unique.add(raw);
    }
    final icons = <String, Uint8List>{};
    final nsfwHosts = <String>{};
    if (unique.isEmpty) return (icons: icons, nsfwHosts: nsfwHosts);

    var cursor = 0;
    Future<void> worker() async {
      while (cursor < unique.length) {
        final raw = unique[cursor++];
        final res = await resolveHost(
          raw,
          isNsfwHost: isNsfwHost,
          fetchViaRelay: fetchViaRelay,
          appIcons: appIcons,
          forceNsfw: forceNsfwHosts.contains(raw),
        );
        if (res.status == SiteIconStatus.nsfw) {
          nsfwHosts.add(raw);
          final norm = normalizeWebsiteHost(raw);
          if (norm != null) nsfwHosts.add(norm);
        } else if (res.status == SiteIconStatus.ready &&
            res.bytes != null &&
            res.bytes!.isNotEmpty) {
          icons[raw] = res.bytes!;
          final norm = normalizeWebsiteHost(raw);
          if (norm != null) icons.putIfAbsent(norm, () => res.bytes!);
        }
      }
    }

    final count = unique.length < _maxConcurrent
        ? unique.length
        : _maxConcurrent;
    await Future.wait([for (var i = 0; i < count; i++) worker()]);
    return (icons: icons, nsfwHosts: nsfwHosts);
  }

  Future<SiteIconResult> _resolveNetworkOrDisk(
    String host,
    HostIconFetcher fetchViaRelay,
  ) async {
    final diskHit = await _readDisk(host);
    if (diskHit != null) return diskHit;

    Uint8List? raw;
    try {
      raw = await fetchViaRelay(host);
    } catch (_) {
      raw = null;
    }
    if (raw == null || raw.isEmpty) {
      try {
        raw = await _ddgFetcher(host);
      } catch (_) {
        raw = null;
      }
    }
    final normalized = raw == null ? null : normalizeFaviconToFlutterBytes(raw);
    if (normalized != null && normalized.isNotEmpty) {
      await _writeDiskHit(host, normalized);
      return SiteIconResult.ready(normalized);
    }
    await _writeDiskMiss(host);
    return const SiteIconResult.unavailable();
  }

  Future<SiteIconResult?> _readDisk(String host) async {
    try {
      final dir = await _cacheDirProvider();
      if (dir == null) return null;
      final key = _cacheFileStem(host);
      final hitFile = File('${dir.path}/$key.img');
      if (await hitFile.exists()) {
        final stat = await hitFile.stat();
        if (_now().difference(stat.modified) < _hitTtl) {
          final bytes = await hitFile.readAsBytes();
          if (bytes.isNotEmpty) return SiteIconResult.ready(bytes);
        }
      }
      final missFile = File('${dir.path}/$key.miss');
      if (await missFile.exists()) {
        final stat = await missFile.stat();
        if (_now().difference(stat.modified) < _missTtl) {
          return const SiteIconResult.unavailable();
        }
      }
    } catch (_) {}
    return null;
  }

  Future<void> _writeDiskHit(String host, Uint8List bytes) async {
    try {
      final dir = await _cacheDirProvider();
      if (dir == null) return;
      if (!await dir.exists()) await dir.create(recursive: true);
      final key = _cacheFileStem(host);
      final miss = File('${dir.path}/$key.miss');
      if (await miss.exists()) await miss.delete();
      await File('${dir.path}/$key.img').writeAsBytes(bytes, flush: true);
    } catch (_) {}
  }

  Future<void> _writeDiskMiss(String host) async {
    try {
      final dir = await _cacheDirProvider();
      if (dir == null) return;
      if (!await dir.exists()) await dir.create(recursive: true);
      final key = _cacheFileStem(host);
      await File('${dir.path}/$key.miss').writeAsString('', flush: true);
    } catch (_) {}
  }

  static Future<Directory?> _defaultCacheDir() async {
    try {
      final base = await getApplicationSupportDirectory();
      return Directory('${base.path}/site_favicons');
    } catch (_) {
      return null;
    }
  }

  static String _cacheFileStem(String host) {
    final safe = host.replaceAll(RegExp(r'[^a-z0-9.-]'), '_');
    var hash = 0x811c9dc5;
    for (final unit in utf8.encode(host)) {
      hash ^= unit;
      hash = (hash * 0x01000193) & 0xffffffff;
    }
    final prefix = safe.length > 40 ? safe.substring(0, 40) : safe;
    return '${prefix}_${hash.toRadixString(16).padLeft(8, '0')}';
  }

  static Future<Uint8List?> _fetchDuckDuckGo(String host) async {
    final client = HttpClient()..connectionTimeout = const Duration(seconds: 4);
    try {
      final uri = Uri.https('icons.duckduckgo.com', '/ip3/$host.ico');
      final req = await client.getUrl(uri).timeout(const Duration(seconds: 5));
      req.headers.set(HttpHeaders.acceptHeader, 'image/*,*/*;q=0.8');
      final resp = await req.close().timeout(const Duration(seconds: 5));
      if (resp.statusCode != HttpStatus.ok) return null;
      final builder = BytesBuilder(copy: false);
      await for (final chunk in resp.timeout(const Duration(seconds: 5))) {
        if (builder.length + chunk.length > _maxBytes) return null;
        builder.add(chunk);
      }
      final bytes = builder.takeBytes();
      return bytes.isEmpty ? null : bytes;
    } catch (_) {
      return null;
    } finally {
      client.close(force: true);
    }
  }
}

/// Convenience helper using Riverpod providers (native NSFW gate + connected relay
/// + DDG fallback) to resolve website favicons for UI pages.
Future<({Map<String, Uint8List> icons, Set<String> nsfwHosts})>
loadSafeWebsiteIcons(
  WidgetRef ref,
  Iterable<String> rawHosts, {
  Map<String, Uint8List> appIcons = const {},
  Set<String> forceNsfwHosts = const {},
}) {
  final enforcer = ref.read(enforcerProvider);
  final session = ref.read(buddySessionProvider);

  Future<bool> checkNsfw(String host) async {
    try {
      return await enforcer.isSuspectedNsfwHost(host);
    } catch (_) {
      return false;
    }
  }

  Future<Uint8List?> fetchRelay(String host) async {
    try {
      if (isDesktopHost) {
        final viaDaemon = await enforcer.fetchRelaySiteFavicon(host);
        if (viaDaemon != null && viaDaemon.isNotEmpty) return viaDaemon;
      }
      if (session is BuddySession) {
        return await session.fetchSiteFavicon(host);
      }
    } catch (_) {}
    return null;
  }

  return SiteFaviconCache.instance.resolveAll(
    rawHosts,
    isNsfwHost: checkNsfw,
    fetchViaRelay: fetchRelay,
    appIcons: appIcons,
    forceNsfwHosts: forceNsfwHosts,
  );
}

/// Normalizes PNG/JPEG/GIF/WebP/ICO favicon bytes into a format Flutter's
/// `Image.memory` reliably renders on both Android and Linux.
Uint8List? normalizeFaviconToFlutterBytes(Uint8List bytes) {
  if (bytes.length < 8) return null;
  // PNG
  if (bytes[0] == 0x89 &&
      bytes[1] == 0x50 &&
      bytes[2] == 0x4E &&
      bytes[3] == 0x47 &&
      bytes[4] == 0x0D &&
      bytes[5] == 0x0A &&
      bytes[6] == 0x1A &&
      bytes[7] == 0x0A) {
    return bytes;
  }
  // JPEG
  if (bytes[0] == 0xFF && bytes[1] == 0xD8 && bytes[2] == 0xFF) {
    return bytes;
  }
  // GIF
  if (bytes[0] == 0x47 &&
      bytes[1] == 0x49 &&
      bytes[2] == 0x46 &&
      bytes[3] == 0x38) {
    return bytes;
  }
  // WebP
  if (bytes.length >= 12 &&
      bytes[0] == 0x52 &&
      bytes[1] == 0x49 &&
      bytes[2] == 0x46 &&
      bytes[3] == 0x46 &&
      bytes[8] == 0x57 &&
      bytes[9] == 0x45 &&
      bytes[10] == 0x42 &&
      bytes[11] == 0x50) {
    return bytes;
  }
  // ICO container (`00 00 01 00`)
  if (bytes[0] == 0x00 &&
      bytes[1] == 0x00 &&
      bytes[2] == 0x01 &&
      bytes[3] == 0x00) {
    return _icoToPng(bytes);
  }
  return null;
}

Uint8List? _icoToPng(Uint8List ico) {
  if (ico.length < 22) return null;
  final data = ByteData.sublistView(ico);
  final count = data.getUint16(4, Endian.little);
  if (count == 0 || ico.length < 6 + count * 16) return null;

  var bestScore = -1;
  Uint8List? bestPng;
  for (var i = 0; i < count; i++) {
    final entryOff = 6 + i * 16;
    final w = ico[entryOff] == 0 ? 256 : ico[entryOff];
    final h = ico[entryOff + 1] == 0 ? 256 : ico[entryOff + 1];
    final bpp = data.getUint16(entryOff + 6, Endian.little);
    final size = data.getUint32(entryOff + 8, Endian.little);
    final offset = data.getUint32(entryOff + 12, Endian.little);
    if (size < 8 || offset + size > ico.length) continue;
    final slice = Uint8List.sublistView(ico, offset, offset + size);
    final score = w * h * (bpp == 0 ? 32 : bpp);
    if (score <= bestScore) continue;
    // Embedded PNG inside ICO
    if (slice.length >= 8 &&
        slice[0] == 0x89 &&
        slice[1] == 0x50 &&
        slice[2] == 0x4E &&
        slice[3] == 0x47) {
      bestScore = score;
      bestPng = Uint8List.fromList(slice);
      continue;
    }
    // Embedded DIB BMP inside ICO
    final decoded = _dibToPng(slice, w, h);
    if (decoded != null) {
      bestScore = score;
      bestPng = decoded;
    }
  }
  return bestPng;
}

Uint8List? _dibToPng(Uint8List dib, int entryW, int entryH) {
  if (dib.length < 40) return null;
  final view = ByteData.sublistView(dib);
  final headerSize = view.getUint32(0, Endian.little);
  if (headerSize < 40 || headerSize > dib.length) return null;
  final width = view.getInt32(4, Endian.little);
  final rawHeight = view.getInt32(8, Endian.little);
  final bpp = view.getUint16(14, Endian.little);
  final compression = view.getUint32(16, Endian.little);
  if (compression != 0) return null;
  final w = width > 0 ? width : entryW;
  final h = rawHeight > 0 ? (rawHeight ~/ 2) : entryH;
  if (w <= 0 || h <= 0 || w > 256 || h > 256) return null;

  final rgba = Uint8List(w * h * 4);
  if (bpp == 32) {
    final xorOffset = headerSize;
    final rowBytes = w * 4;
    if (xorOffset + rowBytes * h > dib.length) return null;
    for (var y = 0; y < h; y++) {
      final srcRow = xorOffset + (h - 1 - y) * rowBytes;
      final dstRow = y * w * 4;
      for (var x = 0; x < w; x++) {
        final s = srcRow + x * 4;
        final d = dstRow + x * 4;
        rgba[d] = dib[s + 2];
        rgba[d + 1] = dib[s + 1];
        rgba[d + 2] = dib[s];
        rgba[d + 3] = dib[s + 3];
      }
    }
  } else if (bpp == 24) {
    final xorOffset = headerSize;
    final rowStride = ((w * 3 + 3) ~/ 4) * 4;
    final andOffset = xorOffset + rowStride * h;
    final andStride = (((w + 7) ~/ 8 + 3) ~/ 4) * 4;
    if (xorOffset + rowStride * h > dib.length) return null;
    final hasAnd = andOffset + andStride * h <= dib.length;
    for (var y = 0; y < h; y++) {
      final srcRow = xorOffset + (h - 1 - y) * rowStride;
      final andRow = andOffset + (h - 1 - y) * andStride;
      final dstRow = y * w * 4;
      for (var x = 0; x < w; x++) {
        final s = srcRow + x * 3;
        final d = dstRow + x * 4;
        final masked =
            hasAnd && ((dib[andRow + (x >> 3)] >> (7 - (x & 7))) & 1) == 1;
        rgba[d] = dib[s + 2];
        rgba[d + 1] = dib[s + 1];
        rgba[d + 2] = dib[s];
        rgba[d + 3] = masked ? 0 : 255;
      }
    }
  } else {
    return null;
  }
  return _encodeRgbaPng(w, h, rgba);
}

Uint8List _encodeRgbaPng(int width, int height, Uint8List rgba) {
  final raw = Uint8List(height * (1 + width * 4));
  for (var y = 0; y < height; y++) {
    final dst = y * (1 + width * 4);
    raw[dst] = 0; // Filter type 0 (None)
    raw.setRange(dst + 1, dst + 1 + width * 4, rgba, y * width * 4);
  }
  final compressed = Uint8List.fromList(zlib.encode(raw));
  final out = BytesBuilder(copy: false);
  out.add(const [0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A]);
  final ihdr = ByteData(13)
    ..setUint32(0, width)
    ..setUint32(4, height)
    ..setUint8(8, 8) // 8-bit
    ..setUint8(9, 6) // RGBA
    ..setUint8(10, 0)
    ..setUint8(11, 0)
    ..setUint8(12, 0);
  _writePngChunk(out, 'IHDR', ihdr.buffer.asUint8List());
  _writePngChunk(out, 'IDAT', compressed);
  _writePngChunk(out, 'IEND', Uint8List(0));
  return out.takeBytes();
}

void _writePngChunk(BytesBuilder out, String type, Uint8List payload) {
  final len = ByteData(4)..setUint32(0, payload.length);
  final typeBytes = ascii.encode(type);
  out.add(len.buffer.asUint8List());
  out.add(typeBytes);
  out.add(payload);
  final crcInput = Uint8List(4 + payload.length)
    ..setRange(0, 4, typeBytes)
    ..setRange(4, 4 + payload.length, payload);
  final crc = ByteData(4)..setUint32(0, _crc32(crcInput));
  out.add(crc.buffer.asUint8List());
}

int _crc32(Uint8List bytes) {
  var crc = 0xFFFFFFFF;
  for (final b in bytes) {
    crc ^= b;
    for (var k = 0; k < 8; k++) {
      crc = (crc & 1) != 0 ? ((crc >>> 1) ^ 0xEDB88320) : (crc >>> 1);
    }
  }
  return (crc ^ 0xFFFFFFFF) & 0xFFFFFFFF;
}
