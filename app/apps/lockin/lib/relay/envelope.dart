import 'dart:async';
import 'dart:convert';
import 'dart:ffi';
import 'dart:io';

import 'package:ffi/ffi.dart';
import 'package:lockin_enforcer/lockin_enforcer.dart' show isDesktopHost;

import 'binaries.dart';

part 'envelope_ops.dart';

const accountabilityPurpose = 'accountability';

const int envelopeVersion = 1;

String _encodeEnvelopeRequest(Map<String, Object?> request) =>
    jsonEncode(<String, Object?>{...request, 'version': envelopeVersion});

/// Envelope helper JSON, version 1.
///
/// Each line is one object. `version` is the integer 1. A request also has
/// `op`. A response also has `ok`. A missing required field, any other
/// version, or a truncated body is rejected.
Map<String, dynamic> decodeEnvelopeLine(String line) {
  final Object? decoded;
  try {
    decoded = jsonDecode(line);
  } on FormatException {
    throw EnvelopeException('json');
  }
  if (decoded is! Map) throw EnvelopeException('json');
  final object = decoded.map((key, value) => MapEntry(key.toString(), value));
  final version = object['version'];
  if (version is! int || version != envelopeVersion) {
    throw EnvelopeException('version');
  }
  if (object['ok'] is! bool) throw EnvelopeException('ok');
  return object;
}

class EnvelopeException implements Exception {
  EnvelopeException(this.message);

  final String message;

  @override
  String toString() => message;
}

class DeviceKey {
  DeviceKey({required this.id, required this.ed25519, required this.x25519});

  final String id;
  final List<int> ed25519;
  final List<int> x25519;
}

class SealedParts {
  SealedParts({
    required this.nonce,
    required this.ciphertext,
    required this.signature,
  });

  final List<int> nonce;
  final List<int> ciphertext;
  final List<int> signature;
}

class MintResult {
  MintResult.ok(this.minutes) : error = null;

  MintResult.failed(this.error) : minutes = 0;

  final int minutes;
  final String? error;

  bool get ok => error == null;
}

class MintCheck {
  MintCheck({
    required this.partner,
    required this.message,
    required this.signature,
    required this.approvedMinutes,
    required this.approved,
  });

  final List<int> partner;
  final List<int> message;
  final List<int> signature;
  final int approvedMinutes;
  final bool approved;
}

/// One long-running `lockin-envelope` process. One JSON line per call.
class EnvelopeHelper {
  EnvelopeHelper._(this._process, this._nativeLine, this._nativeFree);

  final Process? _process;
  final Pointer<Utf8> Function(Pointer<Utf8>)? _nativeLine;
  final void Function(Pointer<Utf8>)? _nativeFree;
  final List<String> _pending = [];
  final List<Completer<String>> _waiters = [];
  Future<void> _tail = Future<void>.value();

  static Future<EnvelopeHelper> start() async {
    if (Platform.isAndroid || Platform.isIOS) {
      return EnvelopeHelper._openNative();
    }
    if (isDesktopHost || Platform.isMacOS) {
      try {
        return EnvelopeHelper._openNative();
      } catch (_) {
        // Fall back to helper subprocess if the native library is absent.
      }
    }
    final process = await Process.start(debugBinary('lockin-envelope'), []);
    final helper = EnvelopeHelper._(process, null, null);
    process.stdout
        .transform(utf8.decoder)
        .transform(const LineSplitter())
        .listen(helper._onLine);
    process.stderr.drain<void>().ignore();
    return helper;
  }

  Future<DeviceKey> keygen() async {
    final response = await _call({'op': 'keygen'});
    return DeviceKey(
      id: _text(response, 'id'),
      ed25519: unhex(_text(response, 'ed25519')),
      x25519: unhex(_text(response, 'x25519')),
    );
  }

  Future<List<int>> pair(String partnershipId) async {
    final response = await _call({
      'op': 'pair',
      'partnership_id': partnershipId,
    });
    return unhex(_text(response, 'root'));
  }

  Future<({String id, List<int> x25519, List<int> kemPublic})>
  pairBegin() async {
    final response = await _call({'op': 'pair_begin'});
    return (
      id: _text(response, 'id'),
      x25519: unhex(_text(response, 'x25519')),
      kemPublic: unhex(_text(response, 'kem_public')),
    );
  }

  Future<({String id, List<int> x25519, List<int> ciphertext})> pairAccept(
    List<int> theirKem,
  ) async {
    final response = await _call({
      'op': 'pair_accept',
      'their_kem': hexEncode(theirKem),
    });
    return (
      id: _text(response, 'id'),
      x25519: unhex(_text(response, 'x25519')),
      ciphertext: unhex(_text(response, 'kem_ciphertext')),
    );
  }

  Future<List<int>> pairRoot({
    required String id,
    required List<int> theirX,
    required String partnershipId,
  }) async {
    final response = await _call({
      'op': 'pair_root',
      'id': id,
      'their_x': hexEncode(theirX),
      'partnership_id': partnershipId,
    });
    return unhex(_text(response, 'root'));
  }

  Future<List<int>> pairFinish({
    required String id,
    required List<int> theirX,
    required List<int> ciphertext,
    required String partnershipId,
  }) async {
    final response = await _call({
      'op': 'pair_finish',
      'id': id,
      'their_x': hexEncode(theirX),
      'kem_ciphertext': hexEncode(ciphertext),
      'partnership_id': partnershipId,
    });
    return unhex(_text(response, 'root'));
  }

  Future<DeviceKey> loadDevice(String directory) async {
    final response = await _call({'op': 'load_device', 'dir': directory});
    return DeviceKey(
      id: _text(response, 'id'),
      ed25519: unhex(_text(response, 'ed25519')),
      x25519: unhex(_text(response, 'x25519')),
    );
  }

  Future<void> saveLinks(
    String directory,
    List<Map<String, Object>> links,
  ) async {
    await _call({'op': 'save_links', 'dir': directory, 'links': links});
  }

  Future<List<Map<String, dynamic>>> loadLinks(String directory) async {
    final response = await _call({'op': 'load_links', 'dir': directory});
    final links = response['links'];
    if (links is! List) return const [];
    return [
      for (final link in links)
        if (link is Map)
          link.map((key, value) => MapEntry(key.toString(), value)),
    ];
  }

  Future<List<int>> contentKey(
    List<int> root, {
    String purpose = accountabilityPurpose,
  }) async {
    final response = await _call({
      'op': 'content_key',
      'root': hexEncode(root),
      'purpose': purpose,
    });
    return unhex(_text(response, 'key'));
  }

  Future<List<int>> sign(String keyId, List<int> message) async {
    final response = await _call({
      'op': 'sign',
      'key_id': keyId,
      'message': hexEncode(message),
    });
    return unhex(_text(response, 'signature'));
  }

  Future<SealedParts> seal({
    required String keyId,
    required List<int> contentKey,
    required String channel,
    required String sender,
    required int counter,
    required int kind,
    required List<int> plaintext,
  }) async {
    final response = await _call({
      'op': 'seal',
      'key_id': keyId,
      'content_key': hexEncode(contentKey),
      'channel': channel,
      'sender': sender,
      'counter': counter,
      'kind': kind,
      'key_epoch': 0,
      'plaintext': hexEncode(plaintext),
    });
    return SealedParts(
      nonce: unhex(_text(response, 'nonce')),
      ciphertext: unhex(_text(response, 'ciphertext')),
      signature: unhex(_text(response, 'signature')),
    );
  }

  Future<List<int>> open({
    required List<int> contentKey,
    required String channel,
    required String sender,
    required int counter,
    required int kind,
    required int keyEpoch,
    required List<int> nonce,
    required List<int> ciphertext,
    required List<int> signature,
    required List<int> senderPublic,
  }) async {
    final response = await _call({
      'op': 'open',
      'content_key': hexEncode(contentKey),
      'channel': channel,
      'sender': sender,
      'counter': counter,
      'kind': kind,
      'key_epoch': keyEpoch,
      'nonce': hexEncode(nonce),
      'ciphertext': hexEncode(ciphertext),
      'signature': hexEncode(signature),
      'sender_public': hexEncode(senderPublic),
    });
    final plain = response['plaintext'];
    if (plain is! String) throw EnvelopeException('missing plaintext');
    return unhex(plain);
  }

  Future<MintResult> mint({
    required List<List<int>> allowed,
    required List<MintCheck> decisions,
    required int askedMinutes,
    required int minApprovals,
    required int cap,
  }) async {
    final response = await _roundTrip({
      'op': 'mint',
      'allowed': [for (final key in allowed) hexEncode(key)],
      'asked_minutes': askedMinutes,
      'min_approvals': minApprovals,
      'cap': cap,
      'decisions': [
        for (final decision in decisions)
          {
            'partner': hexEncode(decision.partner),
            'message': hexEncode(decision.message),
            'signature': hexEncode(decision.signature),
            'approved_minutes': decision.approvedMinutes,
            'approved': decision.approved,
          },
      ],
    });
    if (response['ok'] == true) {
      final minutes = response['minutes'];
      if (minutes is! num) throw EnvelopeException('mint minutes');
      return MintResult.ok(minutes.toInt());
    }
    return MintResult.failed('${response['error']}');
  }

  Future<void> close() async {
    final process = _process;
    if (process == null) return;
    process.kill();
    await process.exitCode;
  }

  static EnvelopeHelper _openNative() {
    final library = openLockinFfi();
    final line = library
        .lookupFunction<
          Pointer<Utf8> Function(Pointer<Utf8>),
          Pointer<Utf8> Function(Pointer<Utf8>)
        >('lockin_envelope_line');
    final free = library
        .lookupFunction<
          Void Function(Pointer<Utf8>),
          void Function(Pointer<Utf8>)
        >('lockin_envelope_free');
    return EnvelopeHelper._(null, line, free);
  }

  Future<Map<String, dynamic>> _call(Map<String, Object?> request) async {
    final response = await _roundTrip(request);
    if (response['ok'] != true) {
      throw EnvelopeException('${response['error']}');
    }
    return response;
  }

  Future<Map<String, dynamic>> _roundTrip(Map<String, Object?> request) {
    final native = _nativeLine;
    if (native != null) return _nativeRoundTrip(request, native);
    final process = _process;
    if (process == null) throw EnvelopeException('envelope helper');
    final ready = _tail;
    final gate = Completer<void>();
    _tail = gate.future;
    return ready.then((_) async {
      try {
        process.stdin.writeln(_encodeEnvelopeRequest(request));
        await process.stdin.flush();
        final line = await _nextLine().timeout(const Duration(seconds: 15));
        return decodeEnvelopeLine(line);
      } finally {
        gate.complete();
      }
    });
  }

  Future<Map<String, dynamic>> _nativeRoundTrip(
    Map<String, Object?> request,
    Pointer<Utf8> Function(Pointer<Utf8>) line,
  ) async {
    final requestPointer = _encodeEnvelopeRequest(request).toNativeUtf8();
    final responsePointer = line(requestPointer);
    malloc.free(requestPointer);
    final text = responsePointer.toDartString();
    _nativeFree?.call(responsePointer);
    return decodeEnvelopeLine(text);
  }

  void _onLine(String line) {
    if (line.isEmpty) return;
    if (_waiters.isNotEmpty) {
      _waiters.removeAt(0).complete(line);
    } else {
      _pending.add(line);
    }
  }

  Future<String> _nextLine() {
    if (_pending.isNotEmpty) return Future<String>.value(_pending.removeAt(0));
    final waiter = Completer<String>();
    _waiters.add(waiter);
    return waiter.future;
  }

  String _text(Map<String, dynamic> response, String key) {
    final value = response[key];
    if (value is! String || value.isEmpty) {
      throw EnvelopeException('missing $key');
    }
    return value;
  }
}

String hexEncode(List<int> bytes) {
  final buffer = StringBuffer();
  for (final byte in bytes) {
    buffer.write(byte.toRadixString(16).padLeft(2, '0'));
  }
  return buffer.toString();
}

/// Opens the in-process Lock-In FFI library for envelope crypto and clocks.
DynamicLibrary openLockinFfi() {
  if (Platform.isIOS) return DynamicLibrary.process();
  if (Platform.isMacOS) {
    Object? lastError;
    for (final candidate in macFfiCandidates()) {
      try {
        return DynamicLibrary.open(candidate);
      } catch (error) {
        lastError = error;
      }
    }
    throw StateError('liblockin_ffi.dylib missing: $lastError');
  }
  return DynamicLibrary.open('liblockin_ffi.so');
}

/// Candidate paths for the Mac FFI dylib, bundled and developer layouts.
List<String> macFfiCandidates() {
  final exe = File(Platform.resolvedExecutable);
  final macOsDir = exe.parent;
  final contentsDir = macOsDir.parent;
  final candidates = <String>[
    'liblockin_ffi.dylib',
    '${macOsDir.path}/liblockin_ffi.dylib',
    '${contentsDir.path}/Frameworks/liblockin_ffi.dylib',
  ];
  var dir = Directory.current;
  for (var i = 0; i < 8; i++) {
    candidates.add('${dir.path}/target/debug/liblockin_ffi.dylib');
    candidates.add(
      '${dir.path}/target/aarch64-apple-darwin/debug/liblockin_ffi.dylib',
    );
    candidates.add('${dir.path}/target/release/liblockin_ffi.dylib');
    candidates.add(
      '${dir.path}/target/aarch64-apple-darwin/release/liblockin_ffi.dylib',
    );
    final parent = dir.parent;
    if (parent.path == dir.path) break;
    dir = parent;
  }
  return candidates;
}

List<int> unhex(String text) {
  if (text.length.isOdd) throw EnvelopeException('bad hex');
  final bytes = <int>[];
  for (var index = 0; index < text.length; index += 2) {
    bytes.add(int.parse(text.substring(index, index + 2), radix: 16));
  }
  return bytes;
}
