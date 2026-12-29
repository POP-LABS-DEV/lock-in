import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:lockin/device/phone_owner/adb.dart';
import 'package:lockin/device/phone_owner/report.dart';
import 'package:lockin/device/phone_owner/shizuku.dart';

void main() {
  test(
    'start Shizuku on the plugged-in phone',
    () async {
      const phone = AdbPhone(
        serial: 'TESTSERIAL0001',
        state: 'device',
        model: 'Pixel 11 Pro',
      );
      final setup = ShizukuSetup(ProcessAdb());
      final before = await setup.inspect(phone);
      // ignore: avoid_print
      print(
        'before installed=${before.installed} server=${before.serverUp} '
        'granted=${before.granted} starter=${before.starterPath}',
      );
      final run = await setup.setup(phone);
      final after = await setup.inspect(phone);
      // ignore: avoid_print
      print('run grants=${run.grantsOk} message=${run.message}');
      for (final step in run.steps) {
        // ignore: avoid_print
        print('step ${step.ok} ${step.title}: ${step.detail}');
      }
      // ignore: avoid_print
      print(
        'after installed=${after.installed} server=${after.serverUp} '
        'granted=${after.granted}',
      );
      expect(
        before.installed,
        isTrue,
        reason: 'Shizuku app should already be installed',
      );
      expect(after.serverUp, isTrue, reason: run.message);
      expect(after.granted, isTrue, reason: run.message);
    },
    skip: Platform.environment['LOCKIN_DEVICE_TEST'] == '1'
        ? false
        : 'drives the plugged-in phone; set LOCKIN_DEVICE_TEST=1',
  );
}
