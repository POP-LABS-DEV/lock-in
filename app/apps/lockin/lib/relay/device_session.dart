import 'dart:convert';
import 'dart:io' as io;

import 'package:crypto/crypto.dart';
import 'package:grpc/grpc.dart';
import 'package:lockin_proto/lockin_proto.dart';

import '../platform/capabilities.dart';
import 'client.dart';
import 'envelope.dart';

const _enrollmentName = 'relay-device.json';

/// Public relay. `LOCKIN_RELAY_ADDR` overrides it for a local relay.
const String publicRelayAddress = 'https://lockin.poplabs.dev';

/// Relay addresses the phone and computer dial for a device session.
List<String> relayAddresses() {
  final chosen = io.Platform.environment['LOCKIN_RELAY_ADDR'];
  if (chosen != null && chosen.isNotEmpty) return [chosen];
  return const [publicRelayAddress];
}

/// Opens a session for [key]. A key the relay already has must sign a
/// challenge. A key it has never seen still registers.
Future<DeviceSession> openRelayDevice({
  required RelayClient client,
  required EnvelopeHelper crypto,
  required DeviceKey key,
  required String directory,
  String displayName = '',
}) async {
  final custom = await readCustomDeviceName(directory);
  final effectiveName = custom.isNotEmpty ? custom : displayName;
  final saved = await _readEnrollment(directory, key.ed25519);
  if (saved != null) {
    final token = await _refreshToken(
      client,
      crypto,
      key,
      saved.deviceId,
      displayName: effectiveName,
    );
    return _deviceSession(key, saved.deviceId, saved.accountId, token);
  }
  final deviceId = _relayDeviceId(key.ed25519);
  try {
    final token = await _refreshToken(
      client,
      crypto,
      key,
      deviceId,
      displayName: effectiveName,
    );
    final session = _deviceSession(key, deviceId, '', token);
    await _writeEnrollment(directory, session, customDisplayName: custom);
    return session;
  } on GrpcError catch (error) {
    if (error.code != StatusCode.notFound) rethrow;
  }
  final registered = await client.devices.registerDevice(
    RegisterDeviceRequest(
      platform: PlatformCapabilities.relayPlatform,
      ed25519PublicKey: key.ed25519,
      x25519PublicKey: key.x25519,
      displayName: effectiveName,
    ),
  );
  final session = _deviceSession(
    key,
    registered.deviceId,
    registered.accountId,
    registered.sessionToken,
  );
  await _writeEnrollment(directory, session, customDisplayName: custom);
  return session;
}

/// Reads the user-configured device name override persisted in [directory]/relay-device.json.
Future<String> readCustomDeviceName(String directory) async {
  final file = io.File('$directory/$_enrollmentName');
  if (!file.existsSync()) return '';
  try {
    final decoded = jsonDecode(await file.readAsString());
    if (decoded is! Map) return '';
    final raw = decoded['customDisplayName'];
    return raw is String ? raw.trim() : '';
  } catch (_) {
    return '';
  }
}

/// Persists a user-configured device name override in [directory]/relay-device.json.
Future<void> saveCustomDeviceName(String directory, String displayName) async {
  final trimmed = displayName.trim();
  await io.Directory(directory).create(recursive: true);
  final file = io.File('$directory/$_enrollmentName');
  final map = <String, Object?>{};
  if (file.existsSync()) {
    try {
      final decoded = jsonDecode(await file.readAsString());
      if (decoded is Map) {
        for (final entry in decoded.entries) {
          map[entry.key.toString()] = entry.value;
        }
      }
    } catch (_) {}
  }
  map['customDisplayName'] = trimmed;
  await file.writeAsString(jsonEncode(map), flush: true);
}

/// Overwrites persisted relay enrollment (used after zero-device account recovery).
Future<void> replaceRelayEnrollment(
  String directory,
  DeviceSession session, {
  String customDisplayName = '',
}) async {
  await io.Directory(directory).create(recursive: true);
  final existing = customDisplayName.trim().isNotEmpty
      ? customDisplayName.trim()
      : await readCustomDeviceName(directory);
  await _writeEnrollment(directory, session, customDisplayName: existing);
}

DeviceSession _deviceSession(
  DeviceKey key,
  String deviceId,
  String accountId,
  String token,
) {
  return DeviceSession(
    keyId: key.id,
    ed25519: key.ed25519,
    x25519: key.x25519,
    deviceId: deviceId,
    accountId: accountId,
    token: token,
  );
}

Future<String> _refreshToken(
  RelayClient client,
  EnvelopeHelper crypto,
  DeviceKey key,
  String deviceId, {
  String displayName = '',
}) async {
  final challenge = await client.getChallenge(deviceId);
  requireChallengeNonce(challenge.nonce);
  final proof = await crypto.sign(
    key.id,
    relayProofMessage(relaySessionChallengeLabel, [
      utf8.encode(deviceId),
      challenge.nonce,
    ]),
  );
  final refreshed = await client.refresh(
    deviceId: deviceId,
    proof: proof,
    displayName: displayName,
  );
  return refreshed.sessionToken;
}

Future<_SavedRelayDevice?> _readEnrollment(
  String directory,
  List<int> ed25519,
) async {
  final file = io.File('$directory/$_enrollmentName');
  if (!file.existsSync()) return null;
  try {
    final decoded = jsonDecode(await file.readAsString());
    if (decoded is! Map) return null;
    final storedKey = decoded['ed25519'];
    final deviceId = decoded['deviceId'];
    final accountId = decoded['accountId'];
    if (storedKey is! String || deviceId is! String || accountId is! String) {
      return null;
    }
    if (deviceId.isEmpty || storedKey != hexEncode(ed25519)) return null;
    return _SavedRelayDevice(deviceId, accountId);
  } on FormatException {
    return null;
  }
}

Future<void> _writeEnrollment(
  String directory,
  DeviceSession session, {
  String customDisplayName = '',
}) async {
  await io.File('$directory/$_enrollmentName').writeAsString(
    jsonEncode({
      'ed25519': hexEncode(session.ed25519),
      'deviceId': session.deviceId,
      'accountId': session.accountId,
      if (customDisplayName.isNotEmpty) 'customDisplayName': customDisplayName,
    }),
    flush: true,
  );
}

/// Lowercase unpadded base32 of the first 16 bytes of SHA-256(ed25519).
String _relayDeviceId(List<int> ed25519) {
  return _base32Lower(sha256.convert(ed25519).bytes.sublist(0, 16));
}

String _base32Lower(List<int> bytes) {
  const alphabet = 'abcdefghijklmnopqrstuvwxyz234567';
  final out = StringBuffer();
  var buffer = 0;
  var bits = 0;
  for (final byte in bytes) {
    buffer = (buffer << 8) | byte;
    bits += 8;
    while (bits >= 5) {
      bits -= 5;
      out.write(alphabet[(buffer >> bits) & 31]);
    }
  }
  if (bits > 0) {
    out.write(alphabet[(buffer << (5 - bits)) & 31]);
  }
  return out.toString();
}

class _SavedRelayDevice {
  const _SavedRelayDevice(this.deviceId, this.accountId);

  final String deviceId;
  final String accountId;
}
