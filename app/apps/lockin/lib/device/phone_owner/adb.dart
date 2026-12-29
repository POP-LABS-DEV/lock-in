import 'dart:async';
import 'dart:io';

class AdbText {
  const AdbText(this.code, this.stdout, [this.stderr = '']);

  final int code;
  final String stdout;
  final String stderr;

  String get combined => '$stdout\n$stderr';

  bool get ok => code == 0;
}

class AdbMissing implements Exception {
  const AdbMissing();
}

abstract class AdbTransport {
  Future<AdbText> call(List<String> args, {Duration? timeout});
}

/// `LOCKIN_ADB`, then the SDK platform-tools binary, then `adb` on `PATH`.
String resolveAdbBinary({
  Map<String, String>? environment,
  bool Function(String path)? exists,
}) {
  final env = environment ?? Platform.environment;
  final pinned = env['LOCKIN_ADB'];
  if (pinned != null && pinned.isNotEmpty) return pinned;
  final home = env['HOME'] ?? '';
  final sdk =
      env['ANDROID_HOME'] ?? env['ANDROID_SDK_ROOT'] ?? '$home/Android/Sdk';
  final bundled = '$sdk/platform-tools/adb';
  final there = exists ?? ((path) => File(path).existsSync());
  if (there(bundled)) return bundled;
  return 'adb';
}

class ProcessAdb implements AdbTransport {
  ProcessAdb({String? binary}) : binary = binary ?? resolveAdbBinary();

  final String binary;

  @override
  Future<AdbText> call(List<String> args, {Duration? timeout}) async {
    try {
      final result = await Process.run(
        binary,
        args,
      ).timeout(timeout ?? const Duration(seconds: 45));
      return AdbText(
        result.exitCode,
        result.stdout.toString(),
        result.stderr.toString(),
      );
    } on ProcessException {
      throw const AdbMissing();
    } on TimeoutException {
      return const AdbText(124, '', 'adb timed out');
    }
  }
}
