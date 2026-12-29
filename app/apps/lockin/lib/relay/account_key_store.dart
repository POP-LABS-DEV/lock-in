import 'dart:io' as io;

import 'package:flutter/services.dart';

const _secrets = MethodChannel('chrisalexanderpop.lockin.app/secrets');
final Map<String, Uint8List> _cachedKeys = <String, Uint8List>{};

/// Reads the 32-byte account key from [directory]/account.key.
///
/// Android stores a Keystore AES-GCM envelope. iOS stores the key in the
/// Keychain and migrates any leftover plaintext file. Desktop keeps a 32-byte
/// file. A 32-byte plaintext file is still accepted so existing installs can
/// upgrade in place.
///
/// A missing file returns null. A file that is present and cannot be opened
/// throws, so a sealed key is never replaced with a newly minted one.
Future<List<int>?> readAccountKey(String directory) async {
  final cached = _cachedKeys[directory];
  if (cached != null) return Uint8List.fromList(cached);
  if (io.Platform.isIOS) {
    final fromKeychain = await _iosLoad();
    if (fromKeychain != null) {
      _cachedKeys[directory] = Uint8List.fromList(fromKeychain);
      return fromKeychain;
    }
  }
  final file = io.File('$directory/account.key');
  if (!await file.exists()) return null;
  final bytes = await file.readAsBytes();
  if (bytes.length == 32) {
    if (io.Platform.isAndroid || io.Platform.isIOS) {
      await writeAccountKey(directory, bytes);
    } else {
      _cachedKeys[directory] = Uint8List.fromList(bytes);
    }
    return bytes;
  }
  if (io.Platform.isAndroid) {
    final opened = await _androidOpen(bytes);
    if (opened != null && opened.length == 32) {
      _cachedKeys[directory] = Uint8List.fromList(opened);
      return opened;
    }
  }
  throw StateError('Account key could not be opened.');
}

/// Persists [key] for [directory]. Phone builds seal or Keychain-store it.
Future<void> writeAccountKey(String directory, List<int> key) async {
  if (key.length != 32) {
    throw StateError('Account key must be 32 bytes.');
  }
  await io.Directory(directory).create(recursive: true);
  final file = io.File('$directory/account.key');
  if (io.Platform.isIOS) {
    await _iosStore(key);
    if (await file.exists()) {
      await file.delete();
    }
    _cachedKeys[directory] = Uint8List.fromList(key);
    return;
  }
  if (io.Platform.isAndroid) {
    final sealed = await _androidSeal(key);
    await file.writeAsBytes(sealed, flush: true);
    _cachedKeys[directory] = Uint8List.fromList(key);
    return;
  }
  await file.writeAsBytes(key, flush: true);
  _cachedKeys[directory] = Uint8List.fromList(key);
}

Future<Uint8List> _androidSeal(List<int> key) async {
  final sealed = await _secrets.invokeMethod<Uint8List>(
    'seal',
    Uint8List.fromList(key),
  );
  if (sealed == null || sealed.isEmpty) {
    throw StateError('Account key could not be sealed.');
  }
  return sealed;
}

Future<List<int>?> _androidOpen(List<int> blob) async {
  final opened = await _secrets.invokeMethod<Uint8List>(
    'open',
    Uint8List.fromList(blob),
  );
  return opened;
}

Future<void> _iosStore(List<int> key) async {
  await _secrets.invokeMethod<void>('storeAccountKey', Uint8List.fromList(key));
}

Future<List<int>?> _iosLoad() async {
  final loaded = await _secrets.invokeMethod<Uint8List>('loadAccountKey');
  if (loaded == null || loaded.length != 32) return null;
  return loaded;
}
