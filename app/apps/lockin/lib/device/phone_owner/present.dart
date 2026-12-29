import 'package:lockin_ui/lockin_ui.dart';

import 'report.dart';
import 'shizuku.dart';

String? keepPhoneSelection(List<AdbPhone> phones, String? current) {
  if (current != null && phones.any((phone) => phone.serial == current)) {
    return current;
  }
  for (final phone in phones) {
    if (phone.ready) return phone.serial;
  }
  if (phones.isEmpty) return null;
  return phones.first.serial;
}

String phoneStateLabel(AdbPhone phone) {
  switch (phone.state) {
    case 'device':
      return 'Ready';
    case 'unauthorized':
      return 'Allow USB';
    case 'offline':
      return 'Offline';
    default:
      return phone.state;
  }
}

List<PhoneOwnerCheck> phoneOwnerChecks(PhoneInspection inspection) {
  if (!inspection.phone.ready) {
    return [
      PhoneOwnerCheck(
        title: 'USB debugging',
        detail: inspection.blockers.first,
        ok: false,
      ),
    ];
  }
  final usersOk = inspection.usersOk && inspection.extraUsers.isEmpty;
  final accountsOk = inspection.accountsOk && inspection.accounts.isEmpty;
  final onPhone = inspection.installed || inspection.alreadyOwner;
  return [
    const PhoneOwnerCheck(
      title: 'USB debugging',
      detail: 'This computer is allowed.',
      ok: true,
    ),
    PhoneOwnerCheck(
      title: 'Lock-In',
      detail: inspection.packageUnreadable
          ? 'Could not check whether Lock-In is installed.'
          : (onPhone
                ? 'The production app is on the phone.'
                : 'Install Lock-In on the phone first.'),
      ok: onPhone && !inspection.packageUnreadable,
    ),
    PhoneOwnerCheck(
      title: 'Users',
      detail: !inspection.usersOk
          ? 'Could not read users on the phone.'
          : (usersOk
                ? 'Only the main user.'
                : userBlocker(inspection.extraUsers)),
      ok: usersOk,
    ),
    PhoneOwnerCheck(
      title: 'Accounts',
      detail: !inspection.accountsOk
          ? 'Could not read accounts on the phone.'
          : (accountsOk
                ? 'No accounts on the phone.'
                : accountBlocker(inspection.accounts)),
      ok: accountsOk,
    ),
    PhoneOwnerCheck(
      title: 'Device owner',
      detail: inspection.alreadyOwner
          ? 'Lock-In is device owner.'
          : (inspection.otherOwner
                ? otherOwnerBlocker(inspection.ownerPackage)
                : (inspection.policyOk
                      ? 'No device owner yet.'
                      : 'Could not read device policy on the phone.')),
      ok: inspection.policyOk && !inspection.otherOwner,
      value: inspection.alreadyOwner ? 'On' : null,
    ),
    if (inspection.alreadyOwner)
      PhoneOwnerCheck(
        title: 'Accessibility repair',
        detail: inspection.secureGranted
            ? 'Lock-In can turn accessibility back on.'
            : 'The WRITE_SECURE_SETTINGS grant is still missing.',
        ok: inspection.secureGranted,
      ),
  ];
}

String shizukuButtonLabel(ShizukuFacts? facts, {required bool busy}) {
  if (busy) return 'Working';
  if (facts == null || !facts.installed) return 'Install Shizuku';
  if (!facts.serverUp) return 'Start Shizuku';
  if (!facts.granted) return 'Grant Shizuku';
  return 'Shizuku is running';
}

List<PhoneOwnerCheck> shizukuChecks(ShizukuFacts facts) {
  return [
    PhoneOwnerCheck(
      title: 'Shizuku app',
      detail: facts.installed
          ? 'The Shizuku app is on the phone.'
          : 'Install Shizuku on the phone first.',
      ok: facts.installed,
    ),
    PhoneOwnerCheck(
      title: 'Shizuku service',
      detail: facts.serverUp
          ? 'shizuku_server is running.'
          : 'The Shizuku service is not running.',
      ok: facts.serverUp,
    ),
    PhoneOwnerCheck(
      title: 'Lock-In access',
      detail: facts.granted
          ? 'Lock-In can use Shizuku.'
          : 'Lock-In does not have the Shizuku permission yet.',
      ok: facts.granted,
    ),
  ];
}
