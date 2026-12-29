import 'package:flutter_test/flutter_test.dart';
import 'package:lockin/device/phone_owner/adb.dart';
import 'package:lockin/device/phone_owner/report.dart';
import 'package:lockin/device/phone_owner/shizuku.dart';

const _pixel = AdbPhone(
  serial: 'TESTSERIAL0001',
  state: 'device',
  model: 'Pixel 11 Pro',
);

const _apk = '/data/app/~~ab==/moe.shizuku.privileged.api-cd==/base.apk';

const _starter =
    '/data/app/~~ab==/moe.shizuku.privileged.api-cd==/lib/arm64/libshizuku.so';

void main() {
  test('the starter path is the installed libshizuku.so', () {
    expect(shizukuLibAbi('arm64-v8a'), 'arm64');
    expect(shizukuLibAbi('armeabi-v7a'), 'arm');
    expect(shizukuLibAbi('nope'), isNull);
    expect(parseShizukuApk('package:$_apk\n'), _apk);
    expect(parseShizukuApk('Unknown package\n'), isNull);
    expect(shizukuStarterPath(_apk, 'arm64-v8a'), _starter);
    expect(safeShizukuStarter(_starter), isTrue);
    expect(safeShizukuStarter('/sdcard/libshizuku.so'), isFalse);
    expect(
      shizukuGranted(
        'moe.shizuku.manager.permission.API_V23: granted=true, flags=[ POLICY_FIXED]',
      ),
      isTrue,
    );
  });

  test('setup starts the server and grants Lock-In', () async {
    final world = _World();
    final adb = _Script(world.answer);
    final run = await ShizukuSetup(
      adb,
      wait: (_) async {},
      polls: 2,
    ).setup(_pixel);

    expect(run.grantsOk, isTrue);
    expect(run.message, 'Shizuku is running and Lock-In can use it.');
    expect(
      adb.calls.map((call) => call.join(' ')),
      contains('-s ${_pixel.serial} shell $_starter'),
    );
    expect(
      adb.calls.map((call) => call.join(' ')),
      contains(
        '-s ${_pixel.serial} shell pm grant chrisalexanderpop.lockin.app moe.shizuku.manager.permission.API_V23',
      ),
    );
    expect(_wiped(adb.calls), isFalse);
    expect(adb.calls.any((call) => call.contains('cp')), isFalse);
  });

  test('a running server is left running and still granted', () async {
    final world = _World()..serverUp = true;
    final adb = _Script(world.answer);
    final run = await ShizukuSetup(adb, wait: (_) async {}).setup(_pixel);
    expect(run.grantsOk, isTrue);
    expect(adb.calls.any((call) => call.contains(_starter)), isFalse);
    expect(_wiped(adb.calls), isFalse);
  });

  test('a missing app does not start a starter', () async {
    final world = _World()..installed = false;
    final adb = _Script(world.answer);
    final run = await ShizukuSetup(adb).setup(_pixel);
    expect(run.message, 'Install Shizuku on the phone first.');
    expect(adb.calls.any((call) => call.contains('libshizuku.so')), isFalse);
    expect(_wiped(adb.calls), isFalse);
  });

  test(
    'an in-place start that fails is copied to /data/local/tmp/shizuku',
    () async {
      final world = _World()..directStartFails = true;
      final adb = _Script(world.answer);
      final run = await ShizukuSetup(
        adb,
        wait: (_) async {},
        polls: 1,
      ).setup(_pixel);
      expect(run.grantsOk, isTrue);
      expect(
        adb.calls.map((call) => call.join(' ')),
        contains('-s ${_pixel.serial} shell cp $_starter $shizukuStarterCopy'),
      );
      expect(
        adb.calls.map((call) => call.join(' ')),
        contains('-s ${_pixel.serial} shell $shizukuStarterCopy'),
      );
      expect(_wiped(adb.calls), isFalse);
    },
  );
}

class _World {
  bool installed = true;
  bool serverUp = false;
  bool granted = false;
  bool directStartFails = false;

  AdbText answer(List<String> args) {
    final cmd = args.join(' ');
    if (cmd.contains('pm path')) {
      if (!installed) return const AdbText(1, 'Unknown package\n');
      return const AdbText(0, 'package:$_apk\n');
    }
    if (cmd.contains('getprop')) return const AdbText(0, 'arm64-v8a\n');
    if (cmd.contains('pidof')) {
      return serverUp ? const AdbText(0, '4321\n') : const AdbText(1, '');
    }
    if (cmd.contains('dumpsys package')) {
      return AdbText(
        0,
        granted
            ? 'moe.shizuku.manager.permission.API_V23: granted=true\n'
            : 'moe.shizuku.manager.permission.API_V23: granted=false\n',
      );
    }
    if (args.isNotEmpty && args.last == _starter) {
      if (!directStartFails) serverUp = true;
      return AdbText(
        directStartFails ? 126 : 0,
        directStartFails ? '' : 'info: shizuku_server pid is 4321\n',
        directStartFails ? 'Permission denied' : '',
      );
    }
    if (args.contains('cp')) return const AdbText(0, '');
    if (args.contains('chmod')) return const AdbText(0, '');
    if (args.isNotEmpty && args.last == shizukuStarterCopy) {
      serverUp = true;
      return const AdbText(0, 'info: shizuku_server pid is 4321\n');
    }
    if (cmd.contains('pm grant')) {
      granted = true;
      return const AdbText(0, '');
    }
    if (cmd.contains('install')) {
      installed = true;
      return const AdbText(0, 'Success\n');
    }
    return AdbText(1, '', 'unexpected $cmd');
  }
}

class _Script implements AdbTransport {
  _Script(this.onCall);

  final AdbText Function(List<String> args) onCall;
  final calls = <List<String>>[];

  @override
  Future<AdbText> call(List<String> args, {Duration? timeout}) async {
    calls.add(List<String>.from(args));
    return onCall(args);
  }
}

bool _wiped(List<List<String>> calls) {
  const banned = ['clear', 'disable-user', 'remove-user', 'wipe'];
  for (final call in calls) {
    for (final arg in call) {
      if (banned.contains(arg)) return true;
    }
  }
  return false;
}
