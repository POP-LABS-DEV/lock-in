import 'dart:io';

/// Default path for the daemon-maintained protection flag file.
const defaultProtectionFlagPath = '/var/lib/lockin/protection-active';

/// Default path for the `lockind` Unix domain IPC socket.
const defaultDaemonSocketPath = '/run/lockin/lockind.sock';

/// Default sysfs directory for the `lockin0` TUN interface.
const defaultTunnelDirPath = '/sys/class/net/lockin0';

/// Default sysfs operstate file for the `lockin0` TUN interface.
const defaultTunnelOperstatePath = '/sys/class/net/lockin0/operstate';

/// Help text printed for `--help`, `-h`, and `help`.
const lockinCliUsage = '''
Usage: lockin [COMMAND]

Commands:
  status      Print protection, daemon, and tunnel status
  help        Show this help message

Options:
  -h, --help  Show this help message

Run with no arguments to open the Lock-In window.
''';

/// Parsed CLI command intent for the `lockin` executable.
enum CliCommandKind { gui, status, help, unknown }

/// Result of parsing command-line arguments passed to `lockin`.
class CliCommand {
  const CliCommand.gui() : kind = CliCommandKind.gui, unknownArg = null;
  const CliCommand.status() : kind = CliCommandKind.status, unknownArg = null;
  const CliCommand.help() : kind = CliCommandKind.help, unknownArg = null;
  const CliCommand.unknown(this.unknownArg) : kind = CliCommandKind.unknown;

  final CliCommandKind kind;
  final String? unknownArg;
}

/// Parses `lockin` command-line arguments without triggering GUI startup.
CliCommand parseCliArgs(List<String> args) {
  if (args.isEmpty) {
    return const CliCommand.gui();
  }
  for (final arg in args) {
    if (arg == '--help' || arg == '-h') {
      return const CliCommand.help();
    }
  }
  final first = args.first;
  if (first == 'help') {
    return args.length == 1
        ? const CliCommand.help()
        : CliCommand.unknown(args[1]);
  }
  if (first == 'status') {
    return args.length == 1
        ? const CliCommand.status()
        : CliCommand.unknown(args[1]);
  }
  for (final arg in args) {
    if (!arg.startsWith('--route=')) {
      return CliCommand.unknown(arg);
    }
  }
  return const CliCommand.gui();
}

/// State of `/var/lib/lockin/protection-active`.
enum ProtectionState { active, inactive, unreadable }

/// Point-in-time status snapshot readable without root privileges.
class CliStatusSnapshot {
  const CliStatusSnapshot({
    required this.protection,
    required this.daemonSocketReachable,
    this.daemonServiceState,
    required this.tunnelPresent,
    this.tunnelOperState,
  });

  final ProtectionState protection;
  final bool daemonSocketReachable;
  final String? daemonServiceState;
  final bool tunnelPresent;
  final String? tunnelOperState;

  bool get daemonLikelyRunning =>
      daemonSocketReachable || daemonServiceState == 'active';
}

/// Formats a [CliStatusSnapshot] into concise plain-text output.
String formatCliStatus(CliStatusSnapshot snapshot) {
  final protectionText = switch (snapshot.protection) {
    ProtectionState.active => 'on',
    ProtectionState.inactive => 'off',
    ProtectionState.unreadable => 'unknown (unreadable)',
  };

  final service = snapshot.daemonServiceState?.trim();
  final socketLabel = snapshot.daemonSocketReachable
      ? 'socket reachable'
      : 'socket unreachable';
  final daemonText =
      (service != null && service.isNotEmpty && service != 'unknown')
      ? '$service ($socketLabel)'
      : (snapshot.daemonSocketReachable
            ? 'running (socket reachable)'
            : 'not reachable');

  final oper = snapshot.tunnelOperState?.trim();
  final String tunnelText;
  if (snapshot.tunnelPresent) {
    if (oper == 'up') {
      tunnelText = 'lockin0 up';
    } else if (oper == 'down') {
      tunnelText = 'lockin0 down';
    } else if (oper != null && oper.isNotEmpty) {
      tunnelText = 'lockin0 present (operstate: $oper)';
    } else {
      tunnelText = 'lockin0 present';
    }
  } else if (snapshot.daemonLikelyRunning) {
    tunnelText = 'lockin0 absent (NFQUEUE direct or DNS-only mode requires root to inspect)';
  } else {
    tunnelText = 'down (lockin0 absent)';
  }

  return 'Protection: $protectionText\n'
      'Daemon:     $daemonText\n'
      'Tunnel:     $tunnelText\n';
}

/// Reads protection, daemon, and tunnel status from local paths and systemd.
Future<CliStatusSnapshot> readCliStatus({
  String protectionFlagPath = defaultProtectionFlagPath,
  String daemonSocketPath = defaultDaemonSocketPath,
  String tunnelDirPath = defaultTunnelDirPath,
  String tunnelOperstatePath = defaultTunnelOperstatePath,
  Future<bool> Function(String socketPath)? probeSocket,
  Future<String?> Function()? probeService,
}) async {
  final protection = _readProtectionState(protectionFlagPath);
  final socketReachable = await (probeSocket ?? _defaultProbeSocket)(
    daemonSocketPath,
  );
  final serviceState = await (probeService ?? _defaultProbeService)();
  final tunnelPresent = _dirExists(tunnelDirPath);
  final tunnelOperState = tunnelPresent
      ? _readTrimmedFileOrNull(tunnelOperstatePath)
      : null;

  return CliStatusSnapshot(
    protection: protection,
    daemonSocketReachable: socketReachable,
    daemonServiceState: serviceState,
    tunnelPresent: tunnelPresent,
    tunnelOperState: tunnelOperState,
  );
}

/// Executes a non-GUI [command] and returns the process exit code.
Future<int> runCliCommand(
  CliCommand command, {
  StringSink? out,
  StringSink? err,
  Future<CliStatusSnapshot> Function()? readStatus,
}) async {
  final stdoutSink = out ?? stdout;
  final stderrSink = err ?? stderr;
  switch (command.kind) {
    case CliCommandKind.help:
      stdoutSink.write(lockinCliUsage);
      return 0;
    case CliCommandKind.status:
      final snapshot = await (readStatus ?? readCliStatus)();
      stdoutSink.write(formatCliStatus(snapshot));
      return 0;
    case CliCommandKind.unknown:
      stderrSink.writeln(
        'Unknown argument: ${command.unknownArg ?? ''}\n'
        "Run 'lockin --help' for usage.",
      );
      return 2;
    case CliCommandKind.gui:
      return 0;
  }
}

ProtectionState _readProtectionState(String path) {
  final file = File(path);
  try {
    if (!file.existsSync()) {
      return ProtectionState.inactive;
    }
    final content = file.readAsStringSync().trim();
    return content == '0' ? ProtectionState.inactive : ProtectionState.active;
  } on FileSystemException {
    return ProtectionState.unreadable;
  }
}

bool _dirExists(String path) {
  try {
    return Directory(path).existsSync();
  } on FileSystemException {
    return false;
  }
}

String? _readTrimmedFileOrNull(String path) {
  try {
    final file = File(path);
    if (!file.existsSync()) return null;
    final trimmed = file.readAsStringSync().trim();
    return trimmed.isEmpty ? null : trimmed;
  } on FileSystemException {
    return null;
  }
}

Future<bool> _defaultProbeSocket(String path) async {
  Socket? socket;
  try {
    socket = await Socket.connect(
      InternetAddress(path, type: InternetAddressType.unix),
      0,
      timeout: const Duration(milliseconds: 500),
    );
    return true;
  } on IOException {
    return false;
  } finally {
    socket?.destroy();
  }
}

Future<String?> _defaultProbeService() async {
  try {
    final result = await Process.run('systemctl', [
      'is-active',
      'lockind.service',
    ]);
    final out = result.stdout;
    if (out is String) {
      final trimmed = out.trim();
      if (trimmed.isNotEmpty) return trimmed;
    }
    return null;
  } on ProcessException {
    return null;
  } on IOException {
    return null;
  }
}
