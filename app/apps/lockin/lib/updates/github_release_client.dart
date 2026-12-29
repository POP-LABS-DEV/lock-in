import 'dart:async';
import 'dart:convert';
import 'dart:io';
import 'dart:isolate';

import 'package:crypto/crypto.dart';

import 'update_config.dart';
import 'update_models.dart';
import 'update_sig.dart';

class ReleaseClientException implements Exception {
  const ReleaseClientException(this.message);
  final String message;

  @override
  String toString() => message;
}

/// Fetches signed Lock-In releases from a GitHub releases repository
/// (unauthenticated for public repos, or with an optional read-only PAT for private mirrors).
///
/// Properly handles GitHub release asset 302 redirects by stripping any
/// `Authorization` header when following redirects to external CDN hosts.
class GitHubReleaseClient {
  GitHubReleaseClient({
    required this.config,
    Uri? apiBaseUri,
    HttpClient Function()? httpClientFactory,
    this.allowLoopbackHttp = false,
    Future<bool> Function(String manifestJson, String sigHex, String pubkeyHex)?
    verifyManifest,
  }) : apiBaseUri = apiBaseUri ?? Uri.parse('https://api.github.com'),
       _httpClientFactory = httpClientFactory ?? HttpClient.new,
       // ignore: prefer_initializing_formals
       _verifyManifest = verifyManifest;

  final UpdateConfig config;
  final Uri apiBaseUri;
  final HttpClient Function() _httpClientFactory;

  /// Loopback HTTP is allowed only for unit tests.
  final bool allowLoopbackHttp;
  final Future<bool> Function(
    String manifestJson,
    String sigHex,
    String pubkeyHex,
  )?
  _verifyManifest;

  static const _githubHosts = {
    'api.github.com',
    'github.com',
    'objects.githubusercontent.com',
    'release-assets.githubusercontent.com',
  };

  static const int _maxManifestBytes = 512 * 1024;
  static const int _maxBinaryBytes = 512 * 1024 * 1024;
  static const Duration _timeout = Duration(seconds: 30);

  Future<FetchedRelease> fetchLatest({required String currentVersion}) async {
    if (!config.isConfigured) {
      throw const ReleaseClientException(
        'Updates are not configured in this build.',
      );
    }
    final latestUri = apiBaseUri.resolve(
      '/repos/${config.repo.trim()}/releases/latest',
    );
    final releaseBody = await _getText(
      latestUri,
      accept: 'application/vnd.github+json',
      userAgent: 'Lock-In/$currentVersion',
      maxBytes: _maxManifestBytes,
    );
    final decoded = jsonDecode(releaseBody);
    if (decoded is! Map<String, Object?>) {
      throw const ReleaseClientException('Unexpected GitHub release payload.');
    }
    final rawAssets = decoded['assets'];
    if (rawAssets is! List<Object?>) {
      throw const ReleaseClientException('Release has no downloadable assets.');
    }
    final assetUrls = <String, Uri>{};
    for (final entry in rawAssets) {
      if (entry is! Map<String, Object?>) continue;
      final name = entry['name'];
      final url = entry['url'];
      if (name is String && url is String && url.isNotEmpty) {
        final parsed = Uri.tryParse(url);
        if (parsed != null) assetUrls[name] = parsed;
      }
    }
    final manifestUrl = assetUrls['release.json'];
    final sigUrl = assetUrls['release.json.sig'];
    if (manifestUrl == null || sigUrl == null) {
      throw const ReleaseClientException(
        'Latest release is missing signed manifest files.',
      );
    }

    final manifestJson = await _getText(
      manifestUrl,
      accept: 'application/octet-stream',
      userAgent: 'Lock-In/$currentVersion',
      maxBytes: _maxManifestBytes,
    );
    final manifestSigHex = (await _getText(
      sigUrl,
      accept: 'application/octet-stream',
      userAgent: 'Lock-In/$currentVersion',
      maxBytes: 4096,
    )).trim();
    final verified = await _verifyManifestSignature(
      manifestJson,
      manifestSigHex,
    );
    if (!verified) {
      throw const ReleaseClientException(
        'Release manifest signature verification failed.',
      );
    }
    final manifest = ReleaseManifest.parse(manifestJson);
    if (manifest == null) {
      throw const ReleaseClientException('Could not parse release.json.');
    }
    return FetchedRelease(
      manifest: manifest,
      manifestJson: manifestJson,
      manifestSigHex: manifestSigHex,
      assetDownloadUrls: assetUrls,
    );
  }

  /// Downloads [assetUrl] to [destination], verifies SHA-256 against [expectedSha256],
  /// and reports fractional progress `[0.0, 1.0]` when size is known.
  ///
  /// Reuses an existing verified file at [destination] when its size and SHA-256 already match.
  Future<File> downloadVerifiedAsset({
    required Uri assetUrl,
    required File destination,
    required String expectedSha256,
    required int expectedSize,
    required String currentVersion,
    void Function(double progress)? onProgress,
    void Function(int receivedBytes, int totalBytes)? onBytesProgress,
    void Function()? onVerifying,
  }) async {
    final normalizedExpected = expectedSha256.trim().toLowerCase();
    if (await destination.exists()) {
      final stat = await destination.stat();
      if (expectedSize <= 0 || stat.size == expectedSize) {
        onVerifying?.call();
        final existingDigest = await sha256.bind(destination.openRead()).first;
        if (existingDigest.toString().toLowerCase() == normalizedExpected) {
          onProgress?.call(1.0);
          if (expectedSize > 0) {
            onBytesProgress?.call(expectedSize, expectedSize);
          }
          return destination;
        }
      }
    }

    final client = _httpClientFactory();
    client.connectionTimeout = _timeout;
    try {
      final response = await _openWithAuthRedirect(
        client,
        assetUrl,
        accept: 'application/octet-stream',
        userAgent: 'Lock-In/$currentVersion',
      );
      if (response.statusCode != HttpStatus.ok) {
        throw ReleaseClientException(
          'Asset download failed (HTTP ${response.statusCode}).',
        );
      }

      await destination.parent.create(recursive: true);
      final tmp = File('${destination.path}.part');
      if (await tmp.exists()) await tmp.delete();
      final sink = tmp.openWrite();
      final totalBytes = response.contentLength > 0
          ? response.contentLength
          : expectedSize;
      var received = 0;
      var lastEmitMs = 0;
      var lastRatio = -1.0;
      final watch = Stopwatch()..start();
      try {
        await for (final chunk in response) {
          received += chunk.length;
          if (received > _maxBinaryBytes) {
            throw const ReleaseClientException(
              'Downloaded file exceeded maximum allowed size.',
            );
          }
          sink.add(chunk);
          final ratio = totalBytes > 0
              ? (received / totalBytes).clamp(0.0, 1.0)
              : -1.0;
          final elapsed = watch.elapsedMilliseconds;
          final done = totalBytes > 0 && received >= totalBytes;
          if (done ||
              elapsed - lastEmitMs >= 80 ||
              (ratio >= 0 && ratio - lastRatio >= 0.005)) {
            lastEmitMs = elapsed;
            if (ratio >= 0) {
              lastRatio = ratio;
              onProgress?.call(ratio);
            }
            onBytesProgress?.call(received, totalBytes);
          }
        }
        await sink.flush();
      } finally {
        await sink.close();
      }
      if (totalBytes > 0) {
        onProgress?.call(1.0);
        onBytesProgress?.call(received, totalBytes);
      }

      onVerifying?.call();
      final digest = await sha256.bind(tmp.openRead()).first;
      final actualHex = digest.toString().toLowerCase();
      if (actualHex != normalizedExpected) {
        if (await tmp.exists()) await tmp.delete();
        throw const ReleaseClientException(
          'Downloaded update checksum did not match release manifest.',
        );
      }
      if (await destination.exists()) await destination.delete();
      return await tmp.rename(destination.path);
    } finally {
      client.close(force: true);
    }
  }

  Future<String> _getText(
    Uri uri, {
    required String accept,
    required String userAgent,
    required int maxBytes,
  }) async {
    final client = _httpClientFactory();
    client.connectionTimeout = _timeout;
    try {
      final response = await _openWithAuthRedirect(
        client,
        uri,
        accept: accept,
        userAgent: userAgent,
      );
      if (response.statusCode == HttpStatus.notFound) {
        throw const ReleaseClientException('No published releases found.');
      }
      if (response.statusCode == HttpStatus.unauthorized ||
          response.statusCode == HttpStatus.forbidden) {
        final hasToken = config.token.trim().isNotEmpty;
        throw ReleaseClientException(
          hasToken
              ? 'Update token was rejected by GitHub (expired or invalid).'
              : 'Update check was rate-limited or denied by GitHub.',
        );
      }
      if (response.statusCode != HttpStatus.ok) {
        throw ReleaseClientException(
          'Update server returned HTTP ${response.statusCode}.',
        );
      }
      final bytes = <int>[];
      await for (final chunk in response) {
        bytes.addAll(chunk);
        if (bytes.length > maxBytes) {
          throw const ReleaseClientException('Update metadata was too large.');
        }
      }
      return utf8.decode(bytes);
    } finally {
      client.close(force: true);
    }
  }

  Future<bool> _verifyManifestSignature(
    String manifestJson,
    String manifestSigHex,
  ) async {
    final override = _verifyManifest;
    if (override != null) {
      return override(manifestJson, manifestSigHex, config.pubkeyHex);
    }
    final pubkey = config.pubkeyHex;
    return Isolate.run(
      () => verifyReleaseManifest(
        pubkeyHex: pubkey,
        manifestJson: manifestJson,
        sigHex: manifestSigHex,
      ),
    );
  }

  bool _isLoopback(Uri uri) =>
      uri.host == '127.0.0.1' || uri.host == 'localhost' || uri.host == '::1';

  void _assertAllowedUri(Uri uri) {
    if (allowLoopbackHttp && _isLoopback(uri) && uri.scheme == 'http') {
      return;
    }
    if (uri.scheme != 'https' || !_githubHosts.contains(uri.host)) {
      throw const ReleaseClientException(
        'Update downloads must use HTTPS on an allowed GitHub host.',
      );
    }
  }

  bool _maySendAuth(Uri uri) {
    if (uri.scheme == 'https' && uri.host == 'api.github.com') return true;
    return allowLoopbackHttp && _isLoopback(uri);
  }

  /// Sends authenticated request to the GitHub API and follows up to 3 redirects,
  /// stripping `Authorization` when crossing to a different host (e.g. S3 CDN).
  Future<HttpClientResponse> _openWithAuthRedirect(
    HttpClient client,
    Uri initialUri, {
    required String accept,
    required String userAgent,
  }) async {
    var current = initialUri;
    _assertAllowedUri(current);
    final token = config.token.trim();
    var sendAuth = token.isNotEmpty && _maySendAuth(current);
    for (var hop = 0; hop < 4; hop++) {
      _assertAllowedUri(current);
      final req = await client.getUrl(current).timeout(_timeout);
      req.followRedirects = false;
      req.headers.set(HttpHeaders.userAgentHeader, userAgent);
      req.headers.set(HttpHeaders.acceptHeader, accept);
      if (_maySendAuth(current)) {
        req.headers.set('X-GitHub-Api-Version', '2022-11-28');
        if (sendAuth) {
          req.headers.set(HttpHeaders.authorizationHeader, 'Bearer $token');
        }
      }
      final resp = await req.close().timeout(_timeout);
      if (resp.isRedirect ||
          resp.statusCode == HttpStatus.movedTemporarily ||
          resp.statusCode == HttpStatus.movedPermanently ||
          resp.statusCode == HttpStatus.seeOther ||
          resp.statusCode == HttpStatus.temporaryRedirect) {
        final location = resp.headers.value(HttpHeaders.locationHeader);
        await resp.drain<void>();
        if (location == null || location.isEmpty) {
          throw const ReleaseClientException(
            'Redirect missing Location header.',
          );
        }
        final next = current.resolve(location);
        _assertAllowedUri(next);
        if (next.host != current.host ||
            next.scheme != current.scheme ||
            next.port != current.port) {
          sendAuth = false;
        }
        current = next;
        continue;
      }
      return resp;
    }
    throw const ReleaseClientException('Too many redirects fetching update.');
  }
}
