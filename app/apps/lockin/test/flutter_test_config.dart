import 'dart:async';
import 'dart:ui' as ui;

import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';

const _emptyBytes = <String>{
  'dev.flutter.pigeon.lockin_enforcer.EnforcerApi.readBundle',
  'dev.flutter.pigeon.lockin_enforcer.EnforcerApi.readPendingEdits',
  'dev.flutter.pigeon.lockin_enforcer.EnforcerApi.readActivity',
  'dev.flutter.pigeon.lockin_enforcer.EnforcerApi.activeBlocks',
  'dev.flutter.pigeon.lockin_enforcer.EnforcerApi.powerSnapshot',
  'dev.flutter.pigeon.lockin_enforcer.EnforcerApi.commitment',
  'dev.flutter.pigeon.lockin.DeviceApi.deviceState',
  'dev.flutter.pigeon.lockin.DeviceApi.pendingLink',
  'dev.flutter.pigeon.lockin.DeviceApi.installedApps',
  'dev.flutter.pigeon.lockin.DeviceApi.netState',
  'dev.flutter.pigeon.lockin.DeviceApi.netRuntime',
};

/// Bool reads. A missing reply used to surface after the test had finished.
const _bools = <String, bool>{
  'dev.flutter.pigeon.lockin.DeviceApi.netSetForceSlot': false,
};

/// Pigeon list returns. An empty byte list is the wrong shape and throws.
const _emptyLists = <String>{
  'dev.flutter.pigeon.lockin_enforcer.EnforcerApi.blockReleaseGrants',
};

/// Startup reads of the bundle and device never get a platform reply, so
/// `pumpAndSettle` spins on the rules spinner. Those calls return empty.
/// Any other Lock-In pigeon call with no test handler fails at once. A missing
/// reply used to wait forever. Plugin channels still wait on the engine.
/// A test handler wins.
Future<void> testExecutable(FutureOr<void> Function() testMain) async {
  final binding = TestWidgetsFlutterBinding.ensureInitialized();
  binding.defaultBinaryMessenger.allMessagesHandler =
      (channel, handler, message) {
        if (handler != null) return handler(message);
        if (_emptyBytes.contains(channel)) {
          return Future<ByteData?>.value(
            const StandardMessageCodec().encodeMessage(<Object?>[Uint8List(0)]),
          );
        }
        if (_emptyLists.contains(channel)) {
          return Future<ByteData?>.value(
            const StandardMessageCodec().encodeMessage(<Object?>[<Object?>[]]),
          );
        }
        final flag = _bools[channel];
        if (flag != null) {
          return Future<ByteData?>.value(
            const StandardMessageCodec().encodeMessage(<Object?>[flag]),
          );
        }
        if (channel.startsWith('dev.flutter.pigeon.lockin')) {
          return Future<ByteData?>.value(null);
        }
        final reply = Completer<ByteData?>();
        ui.PlatformDispatcher.instance.sendPlatformMessage(
          channel,
          message,
          reply.complete,
        );
        return reply.future;
      };
  await testMain();
}
