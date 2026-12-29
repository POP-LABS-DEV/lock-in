import 'dart:async';
import 'dart:io';

import 'package:flutter/foundation.dart';
import 'package:flutter_riverpod/legacy.dart';
import 'package:lockin_enforcer/lockin_enforcer.dart'
    show isAndroidHost, isIOSHost, isLinuxDesktop, isMacOSHost;
import 'package:path_provider/path_provider.dart';

/// Permissions, default browser, device admin, protection.
const onboardingSteps = 4;

/// Which first-run step is next. Past the last step means setup is done.
class Onboarding extends ChangeNotifier {
  Onboarding({this.step = onboardingSteps, this.file});

  /// Reads the saved step. A phone with no file starts at the first step.
  /// Linux and Mac skip phone onboarding and open Rules, with setup in Settings.
  /// iPhone runs Screen Time, VPN, and Safari setup.
  static Future<Onboarding> open() async {
    final dir = await getApplicationSupportDirectory();
    final file = File('${dir.path}/onboarding_step');
    if (isLinuxDesktop || isMacOSHost || (!isAndroidHost && !isIOSHost)) {
      return Onboarding(step: onboardingSteps, file: file);
    }
    var step = 0;
    try {
      if (file.existsSync()) {
        step = int.tryParse(file.readAsStringSync().trim()) ?? 0;
      }
    } on FileSystemException {
      step = 0;
    }
    return Onboarding(step: step.clamp(0, onboardingSteps), file: file);
  }

  final File? file;
  int step;

  bool get done => step >= onboardingSteps;

  Future<void> moveTo(int next) async {
    step = next.clamp(0, onboardingSteps);
    notifyListeners();
    await file?.writeAsString('$step', flush: true);
  }

  Future<void> finish() => moveTo(onboardingSteps);
}

/// Done by default, so tests and the gallery skip first-run setup.
final onboardingProvider = ChangeNotifierProvider<Onboarding>(
  (ref) => Onboarding(),
);
