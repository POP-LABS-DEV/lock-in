import 'adb.dart';
import 'report.dart';

/// Runs device-owner setup for the production Lock-In package.
///
/// Refuses while accounts, extra users, or another owner are present.
/// Never clears accounts, never removes a user, and never wipes the phone.
class PhoneOwnerSession {
  PhoneOwnerSession(
    this._adb, {
    this.wait = Future<void>.delayed,
    this.rebootPolls = 90,
  });

  final AdbTransport _adb;
  final Future<void> Function(Duration) wait;
  final int rebootPolls;

  Future<List<AdbPhone>> scan() async {
    final out = await _adb.call([
      'devices',
      '-l',
    ], timeout: const Duration(seconds: 15));
    if (!out.ok && out.combined.toLowerCase().contains('not found')) {
      throw const AdbMissing();
    }
    return parseAdbDevices(out.stdout);
  }

  Future<PhoneInspection> inspect(AdbPhone phone) async {
    _serial(phone.serial);
    if (!phone.ready) return PhoneInspection.unreachable(phone);
    final pm = await _shell(phone.serial, ['pm', 'path', lockinPhonePackage]);
    final policy = await _shell(phone.serial, ['dumpsys', 'device_policy']);
    final accounts = await _shell(phone.serial, ['dumpsys', 'account']);
    final users = await _shell(phone.serial, ['pm', 'list', 'users']);
    final pkg = await _shell(phone.serial, [
      'dumpsys',
      'package',
      lockinPhonePackage,
    ]);
    return inspectOutputs(
      phone: phone,
      pmCode: pm.code,
      pmText: pm.combined,
      policyCode: policy.code,
      policyText: policy.stdout,
      accountsCode: accounts.code,
      accountsText: accounts.stdout,
      usersCode: users.code,
      usersText: users.stdout,
      packageText: pkg.stdout,
    );
  }

  Future<PhoneOwnerRun> provision(AdbPhone phone) async {
    final before = await inspect(phone);
    if (!before.canSetOwner && !before.canGrant) {
      final why = before.blockers.isEmpty
          ? 'This phone is not ready.'
          : before.blockers.first;
      return PhoneOwnerRun.stopped(why);
    }
    final steps = <PhoneOwnerStep>[];
    var suggestReboot = false;
    if (before.canSetOwner) {
      final set = await _setOwner(phone);
      steps.add(set.step);
      suggestReboot = set.suggestReboot;
      if (!set.ok) {
        return PhoneOwnerRun(
          ownerSet: false,
          grantsOk: false,
          suggestReboot: suggestReboot,
          message: set.step.detail,
          steps: steps,
        );
      }
    }
    final grants = await _grants(phone);
    steps.addAll(grants.steps);
    final confirmed = await _ownerIsLockin(phone);
    steps.add(
      PhoneOwnerStep(
        title: 'Read back device owner',
        ok: confirmed,
        detail: confirmed
            ? 'dumpsys shows Lock-In.'
            : 'dumpsys does not show Lock-In as device owner.',
      ),
    );
    if (!confirmed) {
      return PhoneOwnerRun(
        ownerSet: false,
        grantsOk: false,
        suggestReboot: suggestReboot,
        message: 'Device owner did not stick.',
        steps: steps,
      );
    }
    final message = grants.ok
        ? 'Lock-In is device owner on this phone.'
        : 'Lock-In is device owner. ${grants.fault}';
    return PhoneOwnerRun(
      ownerSet: true,
      grantsOk: grants.ok,
      suggestReboot: false,
      message: message,
      steps: steps,
    );
  }

  Future<PhoneOwnerRun> install(AdbPhone phone, String path) async {
    _serial(phone.serial);
    if (!phone.ready) {
      return PhoneOwnerRun.stopped('Allow USB debugging on the phone.');
    }
    final apk = path.trim();
    if (!apk.toLowerCase().endsWith('.apk') ||
        apk.contains('\n') ||
        apk.contains('\r')) {
      return PhoneOwnerRun.stopped('Choose an APK.');
    }
    final out = await _adb.call([
      '-s',
      phone.serial,
      'install',
      '-r',
      apk,
    ], timeout: const Duration(minutes: 3));
    final ok = out.ok;
    final detail = ok ? 'The APK installed.' : _clip(out.combined);
    return PhoneOwnerRun(
      ownerSet: false,
      grantsOk: false,
      suggestReboot: false,
      message: ok ? 'Lock-In is installed on the phone.' : detail,
      steps: [PhoneOwnerStep(title: 'Install Lock-In', ok: ok, detail: detail)],
    );
  }

  Future<PhoneOwnerRun> reboot(AdbPhone phone) async {
    _serial(phone.serial);
    final sent = await _adb.call([
      '-s',
      phone.serial,
      'reboot',
    ], timeout: const Duration(seconds: 20));
    final sentText = sent.combined.toLowerCase();
    if (sentText.contains('device not found') ||
        sentText.contains('no devices')) {
      return PhoneOwnerRun.stopped('The phone is not on adb.');
    }
    for (var i = 0; i < rebootPolls; i++) {
      await wait(const Duration(seconds: 2));
      try {
        final boot = await _shell(phone.serial, [
          'getprop',
          'sys.boot_completed',
        ], timeout: const Duration(seconds: 8));
        if (boot.stdout.trim() == '1') {
          return const PhoneOwnerRun(
            ownerSet: false,
            grantsOk: false,
            suggestReboot: false,
            message: 'The phone is back.',
            steps: [
              PhoneOwnerStep(
                title: 'Reboot',
                ok: true,
                detail: 'Android finished booting.',
              ),
            ],
          );
        }
      } on AdbMissing {
        rethrow;
      } catch (_) {}
    }
    return PhoneOwnerRun.stopped('The phone did not finish booting.');
  }

  Future<_SetResult> _setOwner(AdbPhone phone) async {
    final first = await _shell(phone.serial, [
      'dpm',
      'set-device-owner',
      lockinDeviceAdminComponent,
    ]);
    if (await _ownerIsLockin(phone)) {
      return const _SetResult(
        ok: true,
        suggestReboot: false,
        step: PhoneOwnerStep(
          title: 'Set device owner',
          ok: true,
          detail: 'Device owner is set.',
        ),
      );
    }
    final mid = await inspect(phone);
    if (!mid.canSetOwner) {
      return _SetResult(
        ok: false,
        suggestReboot:
            dpmComplainsAboutAccounts(first.combined) && mid.accounts.isEmpty,
        step: PhoneOwnerStep(
          title: 'Set device owner',
          ok: false,
          detail: _clip(first.combined),
        ),
      );
    }
    final second = await _shell(phone.serial, [
      'dpm',
      'set-device-owner',
      lockinDeviceAdminComponent,
    ]);
    if (await _ownerIsLockin(phone)) {
      return const _SetResult(
        ok: true,
        suggestReboot: false,
        step: PhoneOwnerStep(
          title: 'Set device owner',
          ok: true,
          detail: 'Device owner is set.',
        ),
      );
    }
    final text = '${first.combined}\n${second.combined}';
    return _SetResult(
      ok: false,
      suggestReboot: dpmComplainsAboutAccounts(text),
      step: PhoneOwnerStep(
        title: 'Set device owner',
        ok: false,
        detail: _clip(text),
      ),
    );
  }

  Future<_GrantResult> _grants(AdbPhone phone) async {
    final steps = <PhoneOwnerStep>[];
    final grant = await _shell(phone.serial, [
      'pm',
      'grant',
      lockinPhonePackage,
      lockinSecureSettingsPermission,
    ]);
    steps.add(
      PhoneOwnerStep(
        title: 'Accessibility repair',
        ok: grant.ok,
        detail: grant.ok
            ? 'WRITE_SECURE_SETTINGS is granted.'
            : _clip(grant.combined),
      ),
    );
    final usage = await _shell(phone.serial, [
      'appops',
      'set',
      lockinPhonePackage,
      'GET_USAGE_STATS',
      'allow',
    ]);
    steps.add(
      PhoneOwnerStep(
        title: 'Usage access',
        ok: usage.ok,
        detail: usage.ok ? 'Usage access is allowed.' : _clip(usage.combined),
      ),
    );
    final overlay = await _shell(phone.serial, [
      'appops',
      'set',
      lockinPhonePackage,
      'SYSTEM_ALERT_WINDOW',
      'allow',
    ]);
    steps.add(
      PhoneOwnerStep(
        title: 'Draw over other apps',
        ok: overlay.ok,
        detail: overlay.ok
            ? 'Drawing over other apps is allowed.'
            : _clip(overlay.combined),
      ),
    );
    final ok = grant.ok && usage.ok && overlay.ok;
    final fault = steps
        .where((step) => !step.ok)
        .map((step) => step.detail)
        .join(' ');
    return _GrantResult(ok: ok, fault: fault, steps: steps);
  }

  Future<bool> _ownerIsLockin(AdbPhone phone) async {
    final out = await _shell(phone.serial, ['dumpsys', 'device_policy']);
    if (!out.ok) return false;
    return readDeviceOwnerPackage(out.stdout) == lockinPhonePackage;
  }

  Future<AdbText> _shell(
    String serial,
    List<String> args, {
    Duration? timeout,
  }) {
    _serial(serial);
    return _adb.call(['-s', serial, 'shell', ...args], timeout: timeout);
  }

  void _serial(String serial) {
    if (!validAdbSerial(serial)) {
      throw StateError('Refusing adb serial.');
    }
  }
}

class PhoneOwnerStep {
  const PhoneOwnerStep({
    required this.title,
    required this.ok,
    required this.detail,
  });

  final String title;
  final bool ok;
  final String detail;
}

class PhoneOwnerRun {
  const PhoneOwnerRun({
    required this.ownerSet,
    required this.grantsOk,
    required this.suggestReboot,
    required this.message,
    required this.steps,
  });

  factory PhoneOwnerRun.stopped(String message) {
    return PhoneOwnerRun(
      ownerSet: false,
      grantsOk: false,
      suggestReboot: false,
      message: message,
      steps: const [],
    );
  }

  final bool ownerSet;
  final bool grantsOk;
  final bool suggestReboot;
  final String message;
  final List<PhoneOwnerStep> steps;
}

class _SetResult {
  const _SetResult({
    required this.ok,
    required this.suggestReboot,
    required this.step,
  });

  final bool ok;
  final bool suggestReboot;
  final PhoneOwnerStep step;
}

class _GrantResult {
  const _GrantResult({
    required this.ok,
    required this.fault,
    required this.steps,
  });

  final bool ok;
  final String fault;
  final List<PhoneOwnerStep> steps;
}

String _clip(String text) {
  final flat = text.replaceAll(RegExp(r'\s+'), ' ').trim();
  if (flat.isEmpty) return 'adb failed.';
  if (flat.length <= 280) return flat;
  return '${flat.substring(0, 280)}…';
}
