import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:lockin/cli_status.dart';

void main() {
  group('parseCliArgs', () {
    test('defaults to GUI with no arguments', () {
      expect(parseCliArgs(const []).kind, CliCommandKind.gui);
    });

    test('preserves desktop --route arguments for GUI launch', () {
      expect(
        parseCliArgs(const ['--route=/rules/night']).kind,
        CliCommandKind.gui,
      );
      expect(
        parseCliArgs(const ['--route=/network', '--route=/settings/device'])
            .kind,
        CliCommandKind.gui,
      );
    });

    test('parses status subcommand', () {
      expect(parseCliArgs(const ['status']).kind, CliCommandKind.status);
    });

    test('parses help forms', () {
      expect(parseCliArgs(const ['--help']).kind, CliCommandKind.help);
      expect(parseCliArgs(const ['-h']).kind, CliCommandKind.help);
      expect(parseCliArgs(const ['help']).kind, CliCommandKind.help);
      expect(
        parseCliArgs(const ['status', '--help']).kind,
        CliCommandKind.help,
      );
      expect(
        parseCliArgs(const ['--route=/network', '-h']).kind,
        CliCommandKind.help,
      );
    });

    test('rejects unknown commands, flags, and extra arguments', () {
      final bogusFlag = parseCliArgs(const ['--bogus']);
      expect(bogusFlag.kind, CliCommandKind.unknown);
      expect(bogusFlag.unknownArg, '--bogus');

      final bogusCmd = parseCliArgs(const ['foo']);
      expect(bogusCmd.kind, CliCommandKind.unknown);
      expect(bogusCmd.unknownArg, 'foo');

      final extraStatus = parseCliArgs(const ['status', 'extra']);
      expect(extraStatus.kind, CliCommandKind.unknown);
      expect(extraStatus.unknownArg, 'extra');

      final extraHelp = parseCliArgs(const ['help', 'extra']);
      expect(extraHelp.kind, CliCommandKind.unknown);
      expect(extraHelp.unknownArg, 'extra');
    });
  });

  group('formatCliStatus', () {
    test('formats active protection, active daemon, and lockin0 up', () {
      const snapshot = CliStatusSnapshot(
        protection: ProtectionState.active,
        daemonSocketReachable: true,
        daemonServiceState: 'active',
        tunnelPresent: true,
        tunnelOperState: 'up',
      );
      expect(
        formatCliStatus(snapshot),
        'Protection: on\n'
        'Daemon:     active (socket reachable)\n'
        'Tunnel:     lockin0 up\n',
      );
    });

    test('explains absent lockin0 honestly when daemon is running', () {
      const snapshot = CliStatusSnapshot(
        protection: ProtectionState.active,
        daemonSocketReachable: true,
        daemonServiceState: 'active',
        tunnelPresent: false,
      );
      expect(
        formatCliStatus(snapshot),
        'Protection: on\n'
        'Daemon:     active (socket reachable)\n'
        'Tunnel:     lockin0 absent (NFQUEUE direct or DNS-only mode requires root to inspect)\n',
      );
    });

    test(
      'formats inactive protection, unreachable daemon, and tunnel down',
      () {
        const snapshot = CliStatusSnapshot(
          protection: ProtectionState.inactive,
          daemonSocketReachable: false,
          daemonServiceState: 'inactive',
          tunnelPresent: false,
        );
        expect(
          formatCliStatus(snapshot),
          'Protection: off\n'
          'Daemon:     inactive (socket unreachable)\n'
          'Tunnel:     down (lockin0 absent)\n',
        );
      },
    );

    test('handles missing systemctl output and unknown operstate', () {
      const running = CliStatusSnapshot(
        protection: ProtectionState.unreadable,
        daemonSocketReachable: true,
        tunnelPresent: true,
        tunnelOperState: 'unknown',
      );
      expect(
        formatCliStatus(running),
        'Protection: unknown (unreadable)\n'
        'Daemon:     running (socket reachable)\n'
        'Tunnel:     lockin0 present (operstate: unknown)\n',
      );

      const stopped = CliStatusSnapshot(
        protection: ProtectionState.inactive,
        daemonSocketReachable: false,
        tunnelPresent: true,
        tunnelOperState: 'down',
      );
      expect(
        formatCliStatus(stopped),
        'Protection: off\n'
        'Daemon:     not reachable\n'
        'Tunnel:     lockin0 down\n',
      );
    });
  });

  group('readCliStatus', () {
    late Directory tmp;

    setUp(() {
      tmp = Directory.systemTemp.createTempSync('lockin_cli_status_');
    });

    tearDown(() {
      if (tmp.existsSync()) tmp.deleteSync(recursive: true);
    });

    test('reads protection flag and tunnel operstate files', () async {
      final flag = File('${tmp.path}/protection-active')
        ..writeAsStringSync('1\n');
      final tunnelDir = Directory('${tmp.path}/lockin0')..createSync();
      final oper = File('${tunnelDir.path}/operstate')
        ..writeAsStringSync('up\n');

      final snapshot = await readCliStatus(
        protectionFlagPath: flag.path,
        daemonSocketPath: '${tmp.path}/missing.sock',
        tunnelDirPath: tunnelDir.path,
        tunnelOperstatePath: oper.path,
        probeSocket: (_) async => true,
        probeService: () async => 'active',
      );

      expect(snapshot.protection, ProtectionState.active);
      expect(snapshot.daemonSocketReachable, isTrue);
      expect(snapshot.daemonServiceState, 'active');
      expect(snapshot.tunnelPresent, isTrue);
      expect(snapshot.tunnelOperState, 'up');
    });

    test('treats missing or 0 protection flag as inactive', () async {
      final missing = await readCliStatus(
        protectionFlagPath: '${tmp.path}/does-not-exist',
        daemonSocketPath: '${tmp.path}/missing.sock',
        tunnelDirPath: '${tmp.path}/no-tun',
        tunnelOperstatePath: '${tmp.path}/no-tun/operstate',
        probeSocket: (_) async => false,
        probeService: () async => 'inactive',
      );
      expect(missing.protection, ProtectionState.inactive);
      expect(missing.tunnelPresent, isFalse);

      final zeroFlag = File('${tmp.path}/protection-active')
        ..writeAsStringSync('0\n');
      final disabled = await readCliStatus(
        protectionFlagPath: zeroFlag.path,
        daemonSocketPath: '${tmp.path}/missing.sock',
        tunnelDirPath: '${tmp.path}/no-tun',
        tunnelOperstatePath: '${tmp.path}/no-tun/operstate',
        probeSocket: (_) async => false,
        probeService: () async => null,
      );
      expect(disabled.protection, ProtectionState.inactive);
      expect(disabled.daemonServiceState, isNull);
    });
  });

  group('runCliCommand', () {
    test('prints help and exits 0', () async {
      final out = StringBuffer();
      final err = StringBuffer();
      final code = await runCliCommand(
        const CliCommand.help(),
        out: out,
        err: err,
      );
      expect(code, 0);
      expect(err.toString(), isEmpty);
      expect(out.toString(), contains('lockin'));
      expect(out.toString(), contains('status'));
      expect(out.toString(), contains('--help'));
    });

    test('prints status and exits 0', () async {
      final out = StringBuffer();
      final err = StringBuffer();
      final code = await runCliCommand(
        const CliCommand.status(),
        out: out,
        err: err,
        readStatus: () async => const CliStatusSnapshot(
          protection: ProtectionState.active,
          daemonSocketReachable: true,
          daemonServiceState: 'active',
          tunnelPresent: false,
        ),
      );
      expect(code, 0);
      expect(err.toString(), isEmpty);
      expect(out.toString(), contains('Protection: on'));
      expect(out.toString(), contains('Daemon:     active (socket reachable)'));
      expect(out.toString(), contains('NFQUEUE'));
    });

    test('prints error to stderr and exits 2 for unknown arg', () async {
      final out = StringBuffer();
      final err = StringBuffer();
      final code = await runCliCommand(
        const CliCommand.unknown('--nope'),
        out: out,
        err: err,
      );
      expect(code, 2);
      expect(out.toString(), isEmpty);
      expect(err.toString(), contains('--nope'));
      expect(err.toString(), contains('--help'));
    });
  });
}
