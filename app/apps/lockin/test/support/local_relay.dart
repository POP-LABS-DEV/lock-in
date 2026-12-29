import 'dart:async';
import 'dart:convert';
import 'dart:io' as io;

import 'package:grpc/grpc.dart';
import 'package:lockin/relay/binaries.dart';
import 'package:lockin/relay/client.dart';
import 'package:lockin_proto/lockin_proto.dart';

Future<int> freePort() async {
  final socket = await io.ServerSocket.bind(io.InternetAddress.loopbackIPv4, 0);
  final port = socket.port;
  await socket.close();
  return port;
}

Future<RelayClient> startRelay({
  String attest = 'off',
  String measurement = '',
  String attestFile = '',
}) async {
  Object? last;
  for (var attempt = 0; attempt < 5; attempt++) {
    try {
      return await _startRelay(
        attest: attest,
        measurement: measurement,
        attestFile: attestFile,
      );
    } catch (error) {
      last = error;
      final text = '$error';
      final busy =
          text.contains('AddrInUse') || text.contains('Address already in use');
      if (!busy || attempt == 4) rethrow;
    }
  }
  throw StateError('relay did not start ($last)');
}

Future<RelayClient> _startRelay({
  required String attest,
  required String measurement,
  required String attestFile,
}) async {
  final port = await freePort();
  final stateDir = await io.Directory.systemTemp.createTemp('lockin-relay-');
  final process = await io.Process.start(
    debugBinary('lockin-relay'),
    [],
    environment: {
      'LOCKIN_STATE_DIR': stateDir.path,
      'LOCKIN_RELAY_ADDR': '127.0.0.1:$port',
      'LOCKIN_ATTEST': attest,
      if (measurement.isNotEmpty) 'LOCKIN_ATTEST_MEASUREMENT': measurement,
      if (attestFile.isNotEmpty) 'LOCKIN_ATTEST_FILE': attestFile,
      'RUST_LOG': 'error',
    },
  );
  final stderr = <String>[];
  final client = RelayClient.local(
    process: process,
    channel: grpcChannel(port),
    stateDir: stateDir,
    port: port,
  );
  process.stderr
      .transform(io.systemEncoding.decoder)
      .transform(const LineSplitter())
      .listen((line) {
        stderr.add(line);
        if (stderr.length > 40) stderr.removeAt(0);
      });
  unawaited(process.stdout.drain<void>());
  try {
    final deadline = DateTime.now().add(const Duration(seconds: 15));
    Object? last;
    while (DateTime.now().isBefore(deadline)) {
      if (await process.exitCode.timeout(Duration.zero, onTimeout: () => -1) !=
          -1) {
        break;
      }
      try {
        final socket = await io.Socket.connect(
          io.InternetAddress.loopbackIPv4,
          port,
          timeout: const Duration(milliseconds: 200),
        );
        await socket.close();
        await client.relay.health(HealthRequest());
        return client;
      } catch (error) {
        last = error;
        await Future<void>.delayed(const Duration(milliseconds: 40));
      }
    }
    throw StateError('relay did not start ($last) ${stderr.join('\n')}');
  } catch (error) {
    await client.close();
    rethrow;
  }
}

class AuthorProcess {
  AuthorProcess._(this._process, this._channel, this.port, this._allowFile);

  final io.Process _process;
  final ClientChannel _channel;
  final int port;
  final io.File _allowFile;
  final List<String> _stderr = [];

  late final AuthorServiceClient author = AuthorServiceClient(_channel);

  static Future<AuthorProcess> start(String pubkeyFile) async {
    final port = await freePort();
    final allowDir = await io.Directory.systemTemp.createTemp(
      'lockin-author-allow-',
    );
    final allowFile = io.File('${allowDir.path}/allow.txt');
    await allowFile.writeAsString('');
    final io.Process process;
    try {
      process = await io.Process.start(
        debugBinary('lockin-author'),
        [],
        environment: {
          'PATH': io.Platform.environment['PATH'] ?? '',
          'LOCKIN_LLM_PROVIDER': 'fake',
          'LOCKIN_RELAY_PUBKEY_FILE': pubkeyFile,
          'LOCKIN_AUTHOR_ADDR': '127.0.0.1:$port',
          'LOCKIN_AUTHOR_ALLOW_FILE': allowFile.path,
          'RUST_LOG': 'error',
        },
        includeParentEnvironment: false,
      );
    } catch (_) {
      if (allowDir.existsSync()) await allowDir.delete(recursive: true);
      rethrow;
    }
    final author = AuthorProcess._(process, grpcChannel(port), port, allowFile);
    process.stderr
        .transform(io.systemEncoding.decoder)
        .transform(const LineSplitter())
        .listen(author._keep);
    unawaited(process.stdout.drain<void>());
    final deadline = DateTime.now().add(const Duration(seconds: 15));
    while (DateTime.now().isBefore(deadline)) {
      try {
        final socket = await io.Socket.connect(
          io.InternetAddress.loopbackIPv4,
          port,
          timeout: const Duration(milliseconds: 200),
        );
        await socket.close();
        return author;
      } catch (_) {
        if (await process.exitCode.timeout(
              Duration.zero,
              onTimeout: () => -1,
            ) !=
            -1) {
          break;
        }
        await Future<void>.delayed(const Duration(milliseconds: 50));
      }
    }
    final detail = author._stderr.join('\n');
    await author.close();
    throw StateError('author did not start $detail');
  }

  Future<DraftRuleResponse> draftReddit(List<int> ticket) {
    return author.draftRule(redditBlockRequest(ticket));
  }

  /// An empty allow list admits nobody. The author rereads the file.
  Future<void> allow(String deviceId) async {
    final id = deviceId.trim().toLowerCase();
    if (id.isEmpty) return;
    await _allowFile.writeAsString(
      '$id\n',
      mode: io.FileMode.append,
      flush: true,
    );
  }

  Future<void> close() async {
    await _channel.shutdown();
    _process.kill();
    await _process.exitCode;
    try {
      final parent = _allowFile.parent;
      if (parent.existsSync()) await parent.delete(recursive: true);
    } catch (_) {}
  }

  void _keep(String line) {
    _stderr.add(line);
    if (_stderr.length > 40) _stderr.removeAt(0);
  }
}
