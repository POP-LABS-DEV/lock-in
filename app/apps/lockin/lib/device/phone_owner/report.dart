/// What a plugged-in phone has to look like before device owner can be set.
///
/// Parsing only. Nothing here talks to adb, and nothing here clears accounts,
/// users, or Private Space.
const lockinPhonePackage = 'chrisalexanderpop.lockin.app';

const lockinDeviceAdminComponent =
    '$lockinPhonePackage/$lockinPhonePackage.LockInDeviceAdminReceiver';

const lockinSecureSettingsPermission =
    'android.permission.WRITE_SECURE_SETTINGS';

final _serialOk = RegExp(r'^[A-Za-z0-9:._-]+$');
final _accountLine = RegExp(r'Account \{name=([^,]*), type=([^,}]+)');
final _userLine = RegExp(r'UserInfo\{(\d+):([^:}]+)');

class AdbPhone {
  const AdbPhone({required this.serial, required this.state, this.model = ''});

  final String serial;
  final String state;
  final String model;

  bool get ready => state == 'device';

  String get label => model.isEmpty ? serial : model;
}

class PhoneAccount {
  const PhoneAccount({required this.name, required this.type});

  final String name;
  final String type;
}

class PhoneUser {
  const PhoneUser({required this.id, required this.name});

  final int id;
  final String name;
}

class PhoneInspection {
  const PhoneInspection({
    required this.phone,
    required this.installed,
    required this.ownerPackage,
    required this.policyOk,
    required this.accountsOk,
    required this.usersOk,
    required this.accounts,
    required this.users,
    required this.secureGranted,
    required this.packageUnreadable,
  });

  factory PhoneInspection.unreachable(AdbPhone phone) {
    return PhoneInspection(
      phone: phone,
      installed: false,
      ownerPackage: null,
      policyOk: true,
      accountsOk: true,
      usersOk: true,
      accounts: const [],
      users: const [],
      secureGranted: false,
      packageUnreadable: false,
    );
  }

  final AdbPhone phone;

  /// Null when dumpsys has no device-owner block. Empty when a block names
  /// no package. The production package when Lock-In is the owner.
  final String? ownerPackage;
  final bool installed;
  final bool policyOk;
  final bool accountsOk;
  final bool usersOk;
  final List<PhoneAccount> accounts;
  final List<PhoneUser> users;
  final bool secureGranted;
  final bool packageUnreadable;

  bool get alreadyOwner => ownerPackage == lockinPhonePackage;

  bool get otherOwner => ownerPackage != null && !alreadyOwner;

  List<PhoneUser> get extraUsers => [
    for (final user in users)
      if (user.id != 0) user,
  ];

  bool get canSetOwner =>
      phone.ready &&
      policyOk &&
      accountsOk &&
      usersOk &&
      installed &&
      !packageUnreadable &&
      !alreadyOwner &&
      !otherOwner &&
      accounts.isEmpty &&
      extraUsers.isEmpty;

  bool get canGrant =>
      phone.ready && policyOk && alreadyOwner && !secureGranted;

  List<String> get blockers {
    if (!phone.ready) return [usbBlocker(phone.state)];
    final out = <String>[];
    if (packageUnreadable) {
      out.add('Could not check whether Lock-In is installed.');
    } else if (!installed && !alreadyOwner) {
      out.add('Install Lock-In on the phone first.');
    }
    if (!policyOk) out.add('Could not read device policy on the phone.');
    if (otherOwner) out.add(otherOwnerBlocker(ownerPackage));
    if (!usersOk) {
      out.add('Could not read users on the phone.');
    } else if (extraUsers.isNotEmpty) {
      out.add(userBlocker(extraUsers));
    }
    if (!accountsOk) {
      out.add('Could not read accounts on the phone.');
    } else if (accounts.isNotEmpty) {
      out.add(accountBlocker(accounts));
    }
    return out;
  }
}

String usbBlocker(String state) {
  switch (state) {
    case 'unauthorized':
      return 'Allow USB debugging on the phone.';
    case 'offline':
      return 'The phone is offline. Unplug it and plug it back in.';
    default:
      return 'The phone is not ready for adb ($state).';
  }
}

String otherOwnerBlocker(String? package) {
  final who = package == null || package.isEmpty ? 'another app' : package;
  return 'Device owner is already $who.';
}

String userBlocker(List<PhoneUser> extra) {
  final priv = extra.where(
    (user) => user.name.toLowerCase().contains('private'),
  );
  if (priv.isNotEmpty) {
    return 'Delete Private Space on the phone. Device owner is refused while it exists.';
  }
  return 'Remove the other user (${extra.first.name}) on the phone.';
}

String accountBlocker(List<PhoneAccount> accounts) {
  final google = accounts.where((a) => a.type == 'com.google').length;
  if (google == accounts.length && google == 1) {
    return 'Remove the Google account on the phone, then look again. Add it back after device owner is set.';
  }
  if (google == accounts.length) {
    return 'Remove the $google Google accounts on the phone, then look again. Add them back after device owner is set.';
  }
  return 'Remove every account on the phone, then look again. Add them back after device owner is set.';
}

bool validAdbSerial(String serial) => _serialOk.hasMatch(serial);

bool dpmComplainsAboutAccounts(String text) =>
    text.toLowerCase().contains('account');

List<AdbPhone> parseAdbDevices(String text) {
  final phones = <AdbPhone>[];
  for (final raw in text.split('\n')) {
    final line = raw.trim();
    if (line.isEmpty || line.startsWith('List of devices')) continue;
    if (line.startsWith('*')) continue;
    final parts = line.split(RegExp(r'\s+'));
    if (parts.length < 2) continue;
    final serial = parts[0];
    if (!validAdbSerial(serial)) continue;
    var model = '';
    for (final part in parts.skip(2)) {
      if (part.startsWith('model:')) {
        model = part.substring('model:'.length).replaceAll('_', ' ');
      }
    }
    phones.add(AdbPhone(serial: serial, state: parts[1], model: model));
  }
  return phones;
}

List<PhoneAccount> parseAccounts(String dump) {
  final seen = <String>{};
  final accounts = <PhoneAccount>[];
  for (final match in _accountLine.allMatches(dump)) {
    final name = match.group(1) ?? '';
    final type = match.group(2) ?? '';
    if (name.isEmpty || type.isEmpty) continue;
    if (seen.add('$name|$type')) {
      accounts.add(PhoneAccount(name: name, type: type));
    }
  }
  return accounts;
}

List<PhoneUser> parseUsers(String dump) {
  final users = <PhoneUser>[];
  final seen = <int>{};
  for (final match in _userLine.allMatches(dump)) {
    final id = int.tryParse(match.group(1) ?? '');
    final name = (match.group(2) ?? '').trim();
    if (id == null || name.isEmpty || !seen.add(id)) continue;
    users.add(PhoneUser(id: id, name: name));
  }
  return users;
}

bool readSecureGranted(String dump) {
  final flat = dump.replaceAll(RegExp(r'\s+'), ' ');
  return flat.contains('$lockinSecureSettingsPermission: granted=true') ||
      flat.contains('$lockinSecureSettingsPermission granted=true');
}

/// Package named by a device-owner block, or null when dumpsys has none.
///
/// An empty string means a device-owner block was present and its package
/// could not be read. Profile owner blocks are ignored.
String? readDeviceOwnerPackage(String dump) {
  final blocks = _deviceOwnerBlocks(dump);
  if (blocks.isEmpty) return null;
  for (final block in blocks) {
    if (_ownerPackage(block) == lockinPhonePackage) return lockinPhonePackage;
  }
  return _ownerPackage(blocks.first) ?? '';
}

bool _isDeviceOwnerHeading(String line) {
  final lower = line.trim().toLowerCase();
  const prefix = 'device owner';
  if (!lower.startsWith(prefix)) return false;
  final rest = lower.substring(prefix.length);
  return rest.startsWith(':');
}

int _indentOf(String line) {
  var count = 0;
  for (final code in line.codeUnits) {
    if (code != 0x20 && code != 0x09) break;
    count += 1;
  }
  return count;
}

List<String> _deviceOwnerBlocks(String dump) {
  final lines = dump.split('\n');
  final blocks = <String>[];
  var index = 0;
  while (index < lines.length) {
    if (!_isDeviceOwnerHeading(lines[index])) {
      index += 1;
      continue;
    }
    final headingIndent = _indentOf(lines[index]);
    final body = <String>[lines[index]];
    var next = index + 1;
    while (next < lines.length) {
      final row = lines[next];
      if (row.trim().isEmpty) {
        body.add(row);
        next += 1;
        continue;
      }
      if (_indentOf(row) <= headingIndent) break;
      body.add(row);
      next += 1;
    }
    blocks.add(body.join('\n'));
    index = next;
  }
  return blocks;
}

String? _ownerPackage(String block) {
  const marker = 'ComponentInfo{';
  final info = block.indexOf(marker);
  if (info >= 0) {
    final rest = block.substring(info + marker.length);
    final pkg = rest.split(RegExp(r'[/}]')).first;
    if (pkg.isNotEmpty) return pkg;
  }
  final admin = RegExp(r'admin=([A-Za-z0-9._]+)/').firstMatch(block);
  if (admin != null) return admin.group(1);
  return _packageField(block);
}

String? _packageField(String block) {
  final lower = block.toLowerCase();
  final start = lower.indexOf('package');
  if (start < 0) return null;
  var after = block.substring(start + 'package'.length).trimLeft();
  if (after.startsWith(':') || after.startsWith('=')) {
    after = after.substring(1).trimLeft();
  }
  final end = after.indexOf(RegExp(r'[^A-Za-z0-9._]'));
  final pkg = end < 0 ? after : after.substring(0, end);
  if (pkg.isEmpty) return null;
  return pkg;
}

PhoneInspection inspectOutputs({
  required AdbPhone phone,
  required int pmCode,
  required String pmText,
  required int policyCode,
  required String policyText,
  required int accountsCode,
  required String accountsText,
  required int usersCode,
  required String usersText,
  required String packageText,
}) {
  if (!phone.ready) return PhoneInspection.unreachable(phone);
  final combinedPm = pmText.toLowerCase();
  final packageUnreadable = pmCode == 124 || combinedPm.contains('timed out');
  final installed = pmCode == 0 && pmText.contains('package:');
  final policyOk = policyCode == 0;
  final accountsOk =
      accountsCode == 0 && accountsText.toLowerCase().contains('account');
  final usersOk = usersCode == 0 && usersText.contains('UserInfo');
  return PhoneInspection(
    phone: phone,
    installed: installed,
    ownerPackage: policyOk ? readDeviceOwnerPackage(policyText) : null,
    policyOk: policyOk,
    accountsOk: accountsOk,
    usersOk: usersOk,
    accounts: accountsOk ? parseAccounts(accountsText) : const [],
    users: usersOk ? parseUsers(usersText) : const [],
    secureGranted: readSecureGranted(packageText),
    packageUnreadable: packageUnreadable,
  );
}
