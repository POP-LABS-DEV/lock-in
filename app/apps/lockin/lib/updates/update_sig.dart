import 'dart:convert';
import 'dart:typed_data';

import 'package:crypto/crypto.dart';

/// Domain separation prefix prepended before verifying `release.json`.
const releaseSigDomain = 'lockin-release-v1\u0000';

/// Verifies a hex Ed25519 signature over [manifestJson] under [releaseSigDomain].
///
/// Returns false on any malformed key, signature, or verification failure.
bool verifyReleaseManifest({
  required String pubkeyHex,
  required String manifestJson,
  required String sigHex,
}) {
  final pubkey = _decodeHex(pubkeyHex, 32);
  final signature = _decodeHex(sigHex, 64);
  if (pubkey == null || signature == null) return false;
  final message = Uint8List.fromList([
    ...utf8.encode(releaseSigDomain),
    ...utf8.encode(manifestJson),
  ]);
  return ed25519Verify(
    publicKey: pubkey,
    message: message,
    signature: signature,
  );
}

List<int>? _decodeHex(String raw, int length) {
  final cleaned = raw
      .split('\n')
      .map((line) => line.trim())
      .where((line) => line.isNotEmpty && !line.startsWith('#'))
      .join();
  if (cleaned.length != length * 2) return null;
  final out = Uint8List(length);
  for (var i = 0; i < length; i++) {
    final byte = int.tryParse(cleaned.substring(i * 2, i * 2 + 2), radix: 16);
    if (byte == null) return null;
    out[i] = byte;
  }
  return out;
}

final BigInt _p = (BigInt.one << 255) - BigInt.from(19);
final BigInt _l = BigInt.parse(
  '1000000000000000000000000000000014def9dea2f79cd65812631a5cf5d3ed',
  radix: 16,
);
final BigInt _d = _mod(-BigInt.from(121665) * _inv(BigInt.from(121666)));
final BigInt _i = _powMod(BigInt.two, (_p - BigInt.one) >> 2, _p);

BigInt _mod(BigInt x) {
  final r = x % _p;
  return r.isNegative ? r + _p : r;
}

BigInt _inv(BigInt x) => _powMod(x, _p - BigInt.two, _p);

BigInt _powMod(BigInt base, BigInt exp, BigInt mod) {
  var result = BigInt.one;
  var b = base % mod;
  var e = exp;
  while (e > BigInt.zero) {
    if (e.isOdd) result = (result * b) % mod;
    b = (b * b) % mod;
    e >>= 1;
  }
  return result;
}

class _Point {
  const _Point(this.x, this.y, this.z, this.t);
  final BigInt x;
  final BigInt y;
  final BigInt z;
  final BigInt t;
}

final _Point _zero = _Point(BigInt.zero, BigInt.one, BigInt.one, BigInt.zero);
final _Point _basePoint = _base();

_Point _base() {
  final y = _mod(BigInt.from(4) * _inv(BigInt.from(5)));
  final x = _recoverX(y, 0);
  return _Point(x, y, BigInt.one, _mod(x * y));
}

BigInt _recoverX(BigInt y, int sign) {
  final y2 = _mod(y * y);
  final u = _mod(y2 - BigInt.one);
  final v = _mod(_d * y2 + BigInt.one);
  final xx = _mod(u * _inv(v));
  var x = _powMod(xx, (_p + BigInt.from(3)) >> 3, _p);
  if (_mod(x * x - xx) != BigInt.zero) {
    x = _mod(x * _i);
  }
  if (_mod(x * x - xx) != BigInt.zero) {
    throw StateError('ed25519 decode');
  }
  if (x == BigInt.zero && sign == 1) {
    throw StateError('ed25519 decode');
  }
  if (x.isOdd != (sign == 1)) x = _p - x;
  return x;
}

_Point _add(_Point p, _Point q) {
  final a = _mod((p.y - p.x) * (q.y - q.x));
  final b = _mod((p.y + p.x) * (q.y + q.x));
  final c = _mod(p.t * (BigInt.two * _d) * q.t);
  final d = _mod(p.z * BigInt.two * q.z);
  final e = _mod(b - a);
  final f = _mod(d - c);
  final g = _mod(d + c);
  final h = _mod(b + a);
  return _Point(_mod(e * f), _mod(g * h), _mod(f * g), _mod(e * h));
}

_Point _double(_Point p) => _add(p, p);

_Point _mul(_Point p, BigInt scalar) {
  var result = _zero;
  var base = p;
  var k = scalar;
  while (k > BigInt.zero) {
    if (k.isOdd) result = _add(result, base);
    base = _double(base);
    k >>= 1;
  }
  return result;
}

bool _equal(_Point p, _Point q) {
  return _mod(p.x * q.z - q.x * p.z) == BigInt.zero &&
      _mod(p.y * q.z - q.y * p.z) == BigInt.zero;
}

BigInt _decodeInt(List<int> bytes) {
  var n = BigInt.zero;
  for (var i = bytes.length - 1; i >= 0; i--) {
    n = (n << 8) | BigInt.from(bytes[i]);
  }
  return n;
}

_Point? _decodePoint(List<int> bytes) {
  if (bytes.length != 32) return null;
  final copy = Uint8List.fromList(bytes);
  final sign = (copy[31] >> 7) & 1;
  copy[31] &= 0x7f;
  final y = _decodeInt(copy);
  if (y >= _p) return null;
  try {
    final x = _recoverX(y, sign);
    return _Point(x, y, BigInt.one, _mod(x * y));
  } catch (_) {
    return null;
  }
}

/// RFC 8032 Ed25519 verification.
bool ed25519Verify({
  required List<int> publicKey,
  required List<int> message,
  required List<int> signature,
}) {
  if (publicKey.length != 32 || signature.length != 64) return false;
  final a = _decodePoint(publicKey);
  if (a == null) return false;
  final rBytes = signature.sublist(0, 32);
  final r = _decodePoint(rBytes);
  if (r == null) return false;
  final s = _decodeInt(signature.sublist(32));
  if (s >= _l) return false;
  final hash = sha512.convert([...rBytes, ...publicKey, ...message]).bytes;
  final h = _decodeInt(hash) % _l;
  final left = _mul(_basePoint, s);
  final right = _add(r, _mul(a, h));
  return left.z != BigInt.zero && right.z != BigInt.zero && _equal(left, right);
}
