import 'adb.dart';
import 'report.dart';
import 'session.dart';

/// Official Shizuku manager application id.
const shizukuPackage = 'moe.shizuku.privileged.api';

/// Runtime permission Lock-In needs once the Shizuku server is up.
const shizukuApiPermission = 'moe.shizuku.manager.permission.API_V23';

const shizukuServerName = 'shizuku_server';

/// Stable copy recommended by the Shizuku 13.6 release notes.
const shizukuStarterCopy = '/data/local/tmp/shizuku';

class ShizukuFacts {
  const ShizukuFacts({
    required this.installed,
    required this.serverUp,
    required this.granted,
    this.starterPath,
  });

  final bool installed;
  final bool serverUp;
  final bool granted;

  /// `libshizuku.so` inside the installed app. Null when the apk path is unknown.
  final String? starterPath;

  bool get ready => installed && serverUp && granted;
}

/// Starts Shizuku 13.6 from adb and grants Lock-In.
///
/// The starter is the installed app's `libshizuku.so`. This never clears
/// accounts, users, or the Shizuku app.
class ShizukuSetup {
  ShizukuSetup(this._adb, {this.wait = Future<void>.delayed, this.polls = 8});

  final AdbTransport _adb;
  final Future<void> Function(Duration) wait;
  final int polls;

  Future<ShizukuFacts> inspect(AdbPhone phone) async {
    _serial(phone.serial);
    if (!phone.ready) {
      return const ShizukuFacts(
        installed: false,
        serverUp: false,
        granted: false,
      );
    }
    final pm = await _shell(phone.serial, ['pm', 'path', shizukuPackage]);
    final abi = await _shell(phone.serial, ['getprop', 'ro.product.cpu.abi']);
    final pid = await _shell(phone.serial, ['pidof', shizukuServerName]);
    final dump = await _shell(phone.serial, [
      'dumpsys',
      'package',
      lockinPhonePackage,
    ]);
    final apk = parseShizukuApk(pm.stdout);
    return ShizukuFacts(
      installed: apk != null,
      serverUp: pid.code == 0 && pid.stdout.trim().isNotEmpty,
      granted: shizukuGranted(dump.stdout),
      starterPath: apk == null
          ? null
          : shizukuStarterPath(apk, abi.stdout.trim()),
    );
  }

  Future<PhoneOwnerRun> setup(AdbPhone phone, {String? apkPath}) async {
    _serial(phone.serial);
    if (!phone.ready) {
      return PhoneOwnerRun.stopped('Allow USB debugging on the phone.');
    }
    var facts = await inspect(phone);
    final steps = <PhoneOwnerStep>[];
    if (!facts.installed) {
      final apk = apkPath?.trim() ?? '';
      if (apk.isEmpty) {
        return PhoneOwnerRun.stopped('Install Shizuku on the phone first.');
      }
      if (!apk.toLowerCase().endsWith('.apk') ||
          apk.contains('\n') ||
          apk.contains('\r')) {
        return PhoneOwnerRun.stopped('Choose an APK.');
      }
      final installed = await _adb.call([
        '-s',
        phone.serial,
        'install',
        '-r',
        apk,
      ], timeout: const Duration(minutes: 3));
      final installOk = installed.ok;
      steps.add(
        PhoneOwnerStep(
          title: 'Install Shizuku',
          ok: installOk,
          detail: installOk
              ? 'The Shizuku APK installed.'
              : _clip(installed.combined),
        ),
      );
      if (!installOk) {
        return _done(steps, steps.last.detail, granted: false);
      }
      facts = await inspect(phone);
      if (!facts.installed) {
        steps.add(
          const PhoneOwnerStep(
            title: 'Install Shizuku',
            ok: false,
            detail: 'Shizuku is not on the phone after install.',
          ),
        );
        return _done(steps, steps.last.detail, granted: false);
      }
    }
    if (!facts.serverUp) {
      final started = await _start(phone, facts.starterPath);
      steps.add(started);
      if (!started.ok) return _done(steps, started.detail, granted: false);
    } else {
      steps.add(
        const PhoneOwnerStep(
          title: 'Shizuku service',
          ok: true,
          detail: 'shizuku_server is already running.',
        ),
      );
    }
    final grant = await _shell(phone.serial, [
      'pm',
      'grant',
      lockinPhonePackage,
      shizukuApiPermission,
    ]);
    facts = await inspect(phone);
    steps.add(
      PhoneOwnerStep(
        title: 'Shizuku access',
        ok: facts.granted,
        detail: facts.granted
            ? 'Lock-In can use Shizuku.'
            : _clip(grant.combined),
      ),
    );
    if (!facts.serverUp) {
      return _done(steps, 'Shizuku did not stay running.', granted: false);
    }
    final message = facts.granted
        ? 'Shizuku is running and Lock-In can use it.'
        : 'Shizuku is running. The access grant did not stick.';
    return _done(steps, message, granted: facts.granted);
  }

  Future<PhoneOwnerStep> _start(AdbPhone phone, String? starter) async {
    if (starter == null || !safeShizukuStarter(starter)) {
      return const PhoneOwnerStep(
        title: 'Shizuku service',
        ok: false,
        detail: 'Could not find the Shizuku starter in the installed app.',
      );
    }
    final direct = await _adb.call([
      '-s',
      phone.serial,
      'shell',
      starter,
    ], timeout: const Duration(seconds: 20));
    if (await _waitUntilUp(phone)) {
      return const PhoneOwnerStep(
        title: 'Shizuku service',
        ok: true,
        detail: 'shizuku_server is running.',
      );
    }
    final copied = await _shell(phone.serial, [
      'cp',
      starter,
      shizukuStarterCopy,
    ]);
    final mode = await _shell(phone.serial, [
      'chmod',
      '755',
      shizukuStarterCopy,
    ]);
    if (!copied.ok || !mode.ok) {
      return PhoneOwnerStep(
        title: 'Shizuku service',
        ok: false,
        detail: _clip(
          '${direct.combined}\n${copied.combined}\n${mode.combined}',
        ),
      );
    }
    final retry = await _adb.call([
      '-s',
      phone.serial,
      'shell',
      shizukuStarterCopy,
    ], timeout: const Duration(seconds: 20));
    if (await _waitUntilUp(phone)) {
      return const PhoneOwnerStep(
        title: 'Shizuku service',
        ok: true,
        detail: 'shizuku_server is running.',
      );
    }
    return PhoneOwnerStep(
      title: 'Shizuku service',
      ok: false,
      detail: _clip('${direct.combined}\n${retry.combined}'),
    );
  }

  Future<bool> _waitUntilUp(AdbPhone phone) async {
    for (var i = 0; i < polls; i++) {
      await wait(const Duration(milliseconds: 400));
      final pid = await _shell(phone.serial, ['pidof', shizukuServerName]);
      if (pid.code == 0 && pid.stdout.trim().isNotEmpty) return true;
    }
    return false;
  }

  Future<AdbText> _shell(String serial, List<String> args) {
    _serial(serial);
    return _adb.call(['-s', serial, 'shell', ...args]);
  }

  void _serial(String serial) {
    if (!validAdbSerial(serial)) {
      throw StateError('Refusing adb serial.');
    }
  }
}

PhoneOwnerRun _done(
  List<PhoneOwnerStep> steps,
  String message, {
  required bool granted,
}) {
  return PhoneOwnerRun(
    ownerSet: false,
    grantsOk: granted,
    suggestReboot: false,
    message: message,
    steps: steps,
  );
}

/// `package:/data/app/.../base.apk` from `pm path`, or null.
String? parseShizukuApk(String text) {
  for (final raw in text.split('\n')) {
    final line = raw.trim();
    if (!line.startsWith('package:')) continue;
    final path = line.substring('package:'.length).trim();
    if (path.startsWith('/data/app/') && path.endsWith('/base.apk')) {
      return path;
    }
  }
  return null;
}

/// Maps a `ro.product.cpu.abi` value to Shizuku's lib folder.
String? shizukuLibAbi(String abi) {
  switch (abi.trim()) {
    case 'arm64-v8a':
      return 'arm64';
    case 'armeabi-v7a':
    case 'armeabi':
      return 'arm';
    case 'x86_64':
      return 'x86_64';
    case 'x86':
      return 'x86';
    default:
      return null;
  }
}

/// Starter path for an installed Shizuku apk, or null when the abi is unknown.
String? shizukuStarterPath(String apkPath, String abiProp) {
  final abi = shizukuLibAbi(abiProp);
  if (abi == null || !apkPath.endsWith('/base.apk')) return null;
  if (!apkPath.startsWith('/data/app/')) return null;
  final root = apkPath.substring(0, apkPath.length - 'base.apk'.length);
  final starter = '${root}lib/$abi/libshizuku.so';
  if (!safeShizukuStarter(starter)) return null;
  return starter;
}

bool safeShizukuStarter(String path) {
  return RegExp(
    r'^/data/app/[A-Za-z0-9_./~=-]+/lib/(arm64|arm|x86_64|x86)/libshizuku\.so$',
  ).hasMatch(path);
}

bool shizukuGranted(String dump) {
  final flat = dump.replaceAll(RegExp(r'\s+'), ' ');
  return flat.contains('$shizukuApiPermission: granted=true') ||
      flat.contains('$shizukuApiPermission granted=true');
}

String _clip(String text) {
  final flat = text.replaceAll(RegExp(r'\s+'), ' ').trim();
  if (flat.isEmpty) return 'adb failed.';
  if (flat.length <= 280) return flat;
  return '${flat.substring(0, 280)}…';
}
