import 'package:flutter_test/flutter_test.dart';
import 'package:lockin/device/facts.dart';
import 'package:lockin/device/phone_owner/adb.dart';
import 'package:lockin/device/phone_owner/report.dart';
import 'package:lockin/device/phone_owner/session.dart';

const _pixel = AdbPhone(
  serial: 'TESTSERIAL0001',
  state: 'device',
  model: 'Pixel 8 Pro',
);

const _users = 'Users:\n\tUserInfo{0:Owner:c13} running\n';
const _noAccounts = 'Accounts: 0\n';

const _ownerDump =
    '''
User 0:
  Profile Owner:
    admin=ComponentInfo{dev.lockin.v2/dev.lockin.v2.harness.HarnessDeviceAdminReceiver}
  Device Owner:
    admin=ComponentInfo{$lockinDeviceAdminComponent}
''';

void main() {
  test('the production admin component matches the phone helper command', () {
    expect(deviceOwnerCommand, contains(lockinDeviceAdminComponent));
  });

  test('adb devices keeps phones and drops a junk serial', () {
    const listing = '''
List of devices attached
TESTSERIAL0001       device usb:1-1 product:husky model:Pixel_8_Pro device:husky transport_id:4
emulator-5554        unauthorized
* daemon not running; starting now at tcp:5037

''';
    final phones = parseAdbDevices(listing);
    expect(phones, hasLength(2));
    expect(phones[0].label, 'Pixel 8 Pro');
    expect(phones[0].ready, isTrue);
    expect(phones[1].state, 'unauthorized');
    expect(phones[1].ready, isFalse);
    expect(parseAdbDevices('bad!serial offline'), isEmpty);
  });

  test('device owner ignores a profile owner and a foreign component', () {
    const profile =
        '''
Profile Owner:
  admin=ComponentInfo{$lockinDeviceAdminComponent}
''';
    expect(readDeviceOwnerPackage(profile), isNull);

    const foreign =
        '''
Device Owner:
  admin=ComponentInfo{com.example.other/com.example.other.Admin}
  package=$lockinPhonePackage
''';
    expect(readDeviceOwnerPackage(foreign), 'com.example.other');

    const short =
        '''
Device Owner:
  admin=$lockinPhonePackage/.LockInDeviceAdminReceiver
''';
    expect(readDeviceOwnerPackage(short), lockinPhonePackage);
    expect(readDeviceOwnerPackage(_ownerDump), lockinPhonePackage);
  });

  test('accounts are counted once and users name Private Space', () {
    const dump = '''
Accounts: 2
  Account {name=a@b.c, type=com.google}
  Account {name=a@b.c, type=com.google, mAccessId=1}
  Account {name=x, type=org.example}
''';
    final accounts = parseAccounts(dump);
    expect(accounts, hasLength(2));
    expect(
      accountBlocker(accounts),
      contains('Remove every account on the phone'),
    );
    expect(
      accountBlocker(const [PhoneAccount(name: 'a@b.c', type: 'com.google')]),
      contains('Add it back'),
    );

    final users = parseUsers(
      'UserInfo{0:Owner:c13}\nUserInfo{10:Private space:410}\n',
    );
    expect(users, hasLength(2));
    expect(userBlocker([users[1]]), contains('Delete Private Space'));
  });

  test('a clean phone can be set and an owned phone only needs the grant', () {
    final clean = _inspection();
    expect(clean.canSetOwner, isTrue);
    expect(clean.blockers, isEmpty);
    expect(clean.canGrant, isFalse);

    final owned = _inspection(policy: _ownerDump, secure: true);
    expect(owned.alreadyOwner, isTrue);
    expect(owned.canSetOwner, isFalse);
    expect(owned.canGrant, isFalse);

    final needsGrant = _inspection(policy: _ownerDump);
    expect(needsGrant.canGrant, isTrue);

    final accounts = _inspection(
      accounts: 'Accounts: 1\n  Account {name=a@b.c, type=com.google}\n',
    );
    expect(accounts.canSetOwner, isFalse);
    expect(accounts.blockers.single, contains('Google account'));

    final space = _inspection(
      users:
          'Users:\n\tUserInfo{0:Owner:c13} running\n'
          '\tUserInfo{10:Private space:410} running\n',
    );
    expect(space.blockers.single, contains('Private Space'));

    final other = _inspection(
      policy: 'Device Owner:\n  admin=ComponentInfo{com.example.other/com.example.other.Admin}\n',
    );
    expect(other.blockers.single, contains('com.example.other'));

    final missing = _inspection(pmCode: 1, pm: 'Unknown package\n');
    expect(missing.blockers.single, 'Install Lock-In on the phone first.');

    final unreadUsers = _inspection(users: 'oops\n');
    expect(
      unreadUsers.blockers,
      contains('Could not read users on the phone.'),
    );
  });

  test('the secure-settings grant is read across a line break', () {
    expect(
      readSecureGranted(
        'android.permission.WRITE_SECURE_SETTINGS\n granted=true',
      ),
      isTrue,
    );
    expect(readSecureGranted('granted=false'), isFalse);
  });

  test('adb resolves a pinned binary, then the SDK, then PATH', () {
    expect(
      resolveAdbBinary(environment: const {'LOCKIN_ADB': '/opt/adb'}),
      '/opt/adb',
    );
    expect(
      resolveAdbBinary(
        environment: const {'HOME': '/home/alice'},
        exists: (path) => path == '/home/alice/Android/Sdk/platform-tools/adb',
      ),
      '/home/alice/Android/Sdk/platform-tools/adb',
    );
    expect(
      resolveAdbBinary(
        environment: const {'HOME': '/home/alice'},
        exists: (_) => false,
      ),
      'adb',
    );
  });

  test('provision sets the owner once and does not clear the phone', () async {
    final world = _World();
    final adb = ScriptAdb(world.answer);
    final run = await PhoneOwnerSession(adb).provision(_pixel);

    expect(run.ownerSet, isTrue);
    expect(run.grantsOk, isTrue);
    expect(run.suggestReboot, isFalse);
    expect(_dpmCalls(adb.calls), [
      [
        '-s',
        _pixel.serial,
        'shell',
        'dpm',
        'set-device-owner',
        lockinDeviceAdminComponent,
      ],
    ]);
    expect(
      adb.calls.map((call) => call.join(' ')),
      contains(
        '-s ${_pixel.serial} shell pm grant $lockinPhonePackage $lockinSecureSettingsPermission',
      ),
    );
    expect(_wiped(adb.calls), isFalse);
  });

  test(
    'a stale accounts error is retried once, then a reboot is offered',
    () async {
      final world = _World()..failuresBeforeOwner = 1;
      final adb = ScriptAdb(world.answer);
      final run = await PhoneOwnerSession(adb).provision(_pixel);
      expect(run.ownerSet, isTrue);
      expect(_dpmCalls(adb.calls), hasLength(2));
      expect(_wiped(adb.calls), isFalse);

      final stuck = _World()..failuresBeforeOwner = 9;
      final stuckAdb = ScriptAdb(stuck.answer);
      final failed = await PhoneOwnerSession(stuckAdb).provision(_pixel);
      expect(failed.ownerSet, isFalse);
      expect(failed.suggestReboot, isTrue);
      expect(_dpmCalls(stuckAdb.calls), hasLength(2));
      expect(failed.message.toLowerCase(), contains('account'));
      expect(_wiped(stuckAdb.calls), isFalse);
    },
  );

  test('accounts, Private Space, and another owner never reach dpm', () async {
    final accounts = _World()
      ..accounts = 'Accounts: 1\n  Account {name=a@b.c, type=com.google}\n';
    final space = _World()
      ..users =
          'Users:\n\tUserInfo{0:Owner:c13} running\n'
          '\tUserInfo{10:Private space:410} running\n';
    final other = _World()
      ..fixedPolicy =
          'Device Owner:\n  admin=ComponentInfo{com.example.other/com.example.other.Admin}\n';
    for (final world in [accounts, space, other]) {
      final adb = ScriptAdb(world.answer);
      final run = await PhoneOwnerSession(adb).provision(_pixel);
      expect(run.ownerSet, isFalse);
      expect(_dpmCalls(adb.calls), isEmpty);
      expect(_wiped(adb.calls), isFalse);
    }
  });

  test('accounts that appear after the first try stop the retry', () async {
    final world = _World()
      ..failuresBeforeOwner = 9
      ..accountsAfterFailure = true;
    final adb = ScriptAdb(world.answer);
    final run = await PhoneOwnerSession(adb).provision(_pixel);
    expect(run.ownerSet, isFalse);
    expect(run.suggestReboot, isFalse);
    expect(_dpmCalls(adb.calls), hasLength(1));
    expect(_wiped(adb.calls), isFalse);
  });

  test('an owner that is already set is granted and not set again', () async {
    final world = _World()..already = true;
    final adb = ScriptAdb(world.answer);
    final run = await PhoneOwnerSession(adb).provision(_pixel);
    expect(run.ownerSet, isTrue);
    expect(_dpmCalls(adb.calls), isEmpty);
    expect(
      adb.calls.any(
        (call) => call.any((arg) => arg.contains('WRITE_SECURE_SETTINGS')),
      ),
      isTrue,
    );
    expect(_wiped(adb.calls), isFalse);
  });

  test('an unauthorized phone is not shelled', () async {
    const phone = AdbPhone(serial: 'TESTSERIAL0001', state: 'unauthorized');
    final adb = ScriptAdb((_) => const AdbText(0, ''));
    final session = PhoneOwnerSession(adb);
    final inspection = await session.inspect(phone);
    final run = await session.provision(phone);
    expect(inspection.blockers.single, contains('Allow USB debugging'));
    expect(run.ownerSet, isFalse);
    expect(adb.calls, isEmpty);
  });

  test('reboot waits until Android finishes booting', () async {
    var polls = 0;
    final adb = ScriptAdb((args) {
      if (args.contains('reboot')) return const AdbText(0, '');
      polls += 1;
      return AdbText(0, polls < 2 ? '0\n' : '1\n');
    });
    final run = await PhoneOwnerSession(
      adb,
      wait: (_) async {},
      rebootPolls: 3,
    ).reboot(_pixel);
    expect(run.message, 'The phone is back.');
    expect(polls, 2);
    expect(_wiped(adb.calls), isFalse);
  });

  test('install refuses a non-apk and installs a real one with argv', () async {
    final adb = ScriptAdb((args) {
      expect(args, ['-s', _pixel.serial, 'install', '-r', '/tmp/Lock In.apk']);
      return const AdbText(0, 'Success\n');
    });
    final session = PhoneOwnerSession(adb);
    final refused = await session.install(_pixel, '/tmp/notes.txt');
    expect(refused.message, 'Choose an APK.');
    expect(adb.calls, isEmpty);
    final installed = await session.install(_pixel, '/tmp/Lock In.apk');
    expect(installed.message, 'Lock-In is installed on the phone.');
    expect(_wiped(adb.calls), isFalse);
  });
}

PhoneInspection _inspection({
  String policy = 'Device Owner Type: -1\n',
  String accounts = _noAccounts,
  String users = _users,
  String pm = 'package:/data/app/base.apk\n',
  int pmCode = 0,
  bool secure = false,
}) {
  return inspectOutputs(
    phone: _pixel,
    pmCode: pmCode,
    pmText: pm,
    policyCode: 0,
    policyText: policy,
    accountsCode: 0,
    accountsText: accounts,
    usersCode: 0,
    usersText: users,
    packageText: secure
        ? 'android.permission.WRITE_SECURE_SETTINGS: granted=true\n'
        : 'android.permission.WRITE_SECURE_SETTINGS: granted=false\n',
  );
}

class _World {
  int dpm = 0;
  int failuresBeforeOwner = 0;
  bool already = false;
  bool accountsAfterFailure = false;
  String? fixedPolicy;
  String accounts = _noAccounts;
  String users = _users;

  AdbText answer(List<String> args) {
    final cmd = args.join(' ');
    if (cmd.contains('pm path')) {
      return const AdbText(0, 'package:/data/app/base.apk\n');
    }
    if (cmd.contains('dumpsys account')) {
      if (accountsAfterFailure && dpm > 0) {
        return const AdbText(
          0,
          'Accounts: 1\n  Account {name=a@b.c, type=com.google}\n',
        );
      }
      return AdbText(0, accounts);
    }
    if (cmd.contains('list users')) return AdbText(0, users);
    if (cmd.contains('dumpsys package')) {
      return const AdbText(
        0,
        'android.permission.WRITE_SECURE_SETTINGS: granted=false\n',
      );
    }
    if (cmd.contains('dumpsys device_policy')) {
      if (fixedPolicy != null) return AdbText(0, fixedPolicy!);
      if (already || dpm > failuresBeforeOwner) {
        return const AdbText(0, _ownerDump);
      }
      return const AdbText(0, 'Device Owner Type: -1\n');
    }
    if (cmd.contains('set-device-owner')) {
      dpm += 1;
      if (dpm <= failuresBeforeOwner) {
        return const AdbText(
          255,
          '',
          'Not allowed to set the device owner because there are already some accounts on the device',
        );
      }
      return const AdbText(0, 'Success\n');
    }
    if (cmd.contains('pm grant') || cmd.contains('appops')) {
      return const AdbText(0, '');
    }
    return AdbText(1, '', 'unexpected $cmd');
  }
}

class ScriptAdb implements AdbTransport {
  ScriptAdb(this.onCall);

  final AdbText Function(List<String> args) onCall;
  final calls = <List<String>>[];

  @override
  Future<AdbText> call(List<String> args, {Duration? timeout}) async {
    calls.add(List<String>.from(args));
    return onCall(args);
  }
}

List<List<String>> _dpmCalls(List<List<String>> calls) => [
  for (final call in calls)
    if (call.contains('set-device-owner')) call,
];

bool _wiped(List<List<String>> calls) {
  const banned = ['clear', 'disable-user', 'remove-user', 'wipe'];
  for (final call in calls) {
    for (final arg in call) {
      if (banned.contains(arg)) return true;
    }
  }
  return false;
}
