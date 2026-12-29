import 'dart:async';
import 'dart:io';
import 'dart:typed_data';

import 'package:lockin_ui/lockin_ui.dart';

/// What a speed test asks the network to do. Tests substitute a fake.
abstract class ProbeLink {
  Future<List<String>> lookup(String host, Duration budget);
  Future<void> connect(String host, int port, Duration budget);
  Future<ProbeTransfer> download(Uri uri, Duration budget);
  Future<ProbeTransfer> upload(Uri uri, Uint8List body, Duration budget);
}

class ProbeTransfer {
  const ProbeTransfer({
    required this.bytes,
    required this.millis,
    this.error = '',
  });

  final int bytes;
  final int millis;
  final String error;

  bool get ok => error.isEmpty && bytes > 0;
}

const lookupHost = 'example.com';
const speedHost = 'speed.cloudflare.com';
const downloadBytes = 4000000;
const uploadBytes = 1000000;

final downloadUri = Uri.parse(
  'https://speed.cloudflare.com/__down?bytes=$downloadBytes',
);
final uploadUri = Uri.parse('https://speed.cloudflare.com/__up');

const dnsBudget = Duration(seconds: 5);
const connectBudget = Duration(seconds: 5);
const v6Budget = Duration(seconds: 4);
const transferBudget = Duration(seconds: 12);

const liveProbeTitles = {'DNS lookup', 'IPv4', 'IPv6', 'Download', 'Upload'};

/// Runs the live checks and reports each one as it finishes.
class SpeedProbe {
  SpeedProbe({ProbeLink? link}) : _link = link ?? const IoProbeLink();

  final ProbeLink _link;

  Future<SpeedReport> run({
    required SpeedReport start,
    required void Function(SpeedReport report) onUpdate,
    bool Function()? stopped,
  }) async {
    var report = start.copyWith(
      running: true,
      clearRates: true,
      checks: [
        for (final check in start.checks)
          liveProbeTitles.contains(check.title)
              ? check.copyWith(detail: '', mark: SpeedMark.pending, millis: 0)
              : check,
      ],
    );
    onUpdate(report);

    report = await _timed(
      report,
      onUpdate,
      title: 'DNS lookup',
      body: () async {
        final addresses = await _link.lookup(lookupHost, dnsBudget);
        return _done(addresses.take(2).join(', '));
      },
    );
    if (stopped?.call() == true) return report.copyWith(running: false);

    final speed = await _lookupSpeed(_link, report, onUpdate);
    report = speed.report;
    if (stopped?.call() == true) return report.copyWith(running: false);
    if (!speed.failed) {
      final v4 = [
        for (final address in speed.addresses)
          if (!address.contains(':')) address,
      ];
      final v6 = [
        for (final address in speed.addresses)
          if (address.contains(':')) address,
      ];
      report = await _timed(
        report,
        onUpdate,
        title: 'IPv4',
        body: () async {
          if (v4.isEmpty) throw const SocketException('No IPv4 address');
          await _link.connect(v4.first, 443, connectBudget);
          return _done('${v4.first}:443');
        },
        onOk: (next, millis) => next.copyWith(latencyMs: millis),
      );
      if (stopped?.call() == true) return report.copyWith(running: false);

      report = await _timed(
        report,
        onUpdate,
        title: 'IPv6',
        body: () async {
          if (v6.isEmpty) {
            return const _Outcome('No IPv6 address', mark: SpeedMark.note);
          }
          await _link.connect(v6.first, 443, v6Budget);
          return _done('${v6.first}:443');
        },
      );
      if (stopped?.call() == true) return report.copyWith(running: false);
    }

    report = await _transfer(
      report,
      onUpdate,
      title: 'Download',
      read: () => _link.download(downloadUri, transferBudget),
      apply: (next, transfer) => next.copyWith(
        downBps: _bitsPerSecond(transfer.bytes, transfer.millis),
      ),
    );
    if (stopped?.call() == true) return report.copyWith(running: false);

    final body = Uint8List(uploadBytes);
    report = await _transfer(
      report,
      onUpdate,
      title: 'Upload',
      read: () => _link.upload(uploadUri, body, transferBudget),
      apply: (next, transfer) =>
          next.copyWith(upBps: _bitsPerSecond(transfer.bytes, transfer.millis)),
    );
    report = report.copyWith(running: false);
    onUpdate(report);
    return report;
  }
}

class _Outcome {
  const _Outcome(this.detail, {this.mark = SpeedMark.ok});
  final String detail;
  final SpeedMark mark;
}

_Outcome _done(String detail) => _Outcome(detail);

class _Lookup {
  const _Lookup(this.report, this.addresses, {this.failed = false});

  final SpeedReport report;
  final List<String> addresses;
  final bool failed;
}

Future<_Lookup> _lookupSpeed(
  ProbeLink link,
  SpeedReport report,
  void Function(SpeedReport report) onUpdate,
) async {
  // The address has to come from a lookup on this route. A bare IP such as
  // 1.1.1.1:443 is a resolver, so the privacy hop drops it before the handshake.
  try {
    final addresses = await link.lookup(speedHost, dnsBudget);
    return _Lookup(report, addresses);
  } catch (error) {
    final detail = shortProbeError(error);
    var next = report;
    for (final title in ['IPv4', 'IPv6']) {
      next = next.replace(
        title,
        SpeedCheck(title: title, detail: detail, mark: SpeedMark.fail),
      );
    }
    onUpdate(next);
    return _Lookup(next, const [], failed: true);
  }
}

Future<SpeedReport> _timed(
  SpeedReport report,
  void Function(SpeedReport report) onUpdate, {
  required String title,
  required Future<_Outcome> Function() body,
  SpeedReport Function(SpeedReport next, int millis)? onOk,
}) async {
  final watch = Stopwatch()..start();
  try {
    final outcome = await body();
    final millis = watch.elapsedMilliseconds;
    var next = report.replace(
      title,
      SpeedCheck(
        title: title,
        detail: outcome.detail,
        mark: outcome.mark,
        millis: outcome.mark == SpeedMark.note ? 0 : millis,
      ),
    );
    if (onOk != null && outcome.mark == SpeedMark.ok) {
      next = onOk(next, millis);
    }
    onUpdate(next);
    return next;
  } catch (error) {
    final next = report.replace(
      title,
      SpeedCheck(
        title: title,
        detail: shortProbeError(error),
        mark: SpeedMark.fail,
        millis: watch.elapsedMilliseconds,
      ),
    );
    onUpdate(next);
    return next;
  }
}

Future<SpeedReport> _transfer(
  SpeedReport report,
  void Function(SpeedReport report) onUpdate, {
  required String title,
  required Future<ProbeTransfer> Function() read,
  required SpeedReport Function(SpeedReport next, ProbeTransfer transfer) apply,
}) async {
  final transfer = await _readTransfer(read);
  final next = apply(
    report.replace(
      title,
      SpeedCheck(
        title: title,
        detail: transfer.ok
            ? _size(transfer.bytes)
            : (transfer.error.isEmpty ? 'No data' : transfer.error),
        mark: transfer.ok ? SpeedMark.ok : SpeedMark.fail,
        millis: transfer.millis,
      ),
    ),
    transfer,
  );
  onUpdate(next);
  return next;
}

SpeedReport routeReport(NetworkHomeView view) {
  return SpeedReport(
    checks: [
      SpeedCheck(
        title: 'Capture',
        detail: view.power.running ? 'On' : 'Off',
        mark: view.power.running ? SpeedMark.ok : SpeedMark.note,
      ),
      SpeedCheck(title: 'Peer', detail: view.peer, mark: peerMark(view.peer)),
      SpeedCheck(
        title: 'Resolver',
        detail: view.dns,
        mark: resolverMark(view.dns),
      ),
      const SpeedCheck(title: 'DNS lookup'),
      const SpeedCheck(title: 'IPv4'),
      const SpeedCheck(title: 'IPv6'),
      const SpeedCheck(title: 'Download'),
      const SpeedCheck(title: 'Upload'),
    ],
  );
}

SpeedMark peerMark(String peer) {
  if (peer == 'Peer contacted') return SpeedMark.ok;
  if (peer == 'Lost') return SpeedMark.fail;
  return SpeedMark.note;
}

SpeedMark resolverMark(String dns) {
  if (dns == 'DNS ready' || dns == 'DNS not in use') return SpeedMark.ok;
  if (dns == 'DNS unavailable') return SpeedMark.fail;
  return SpeedMark.note;
}

double _bitsPerSecond(int bytes, int millis) {
  if (bytes <= 0 || millis <= 0) return 0;
  return bytes * 8 / millis * 1000;
}

Future<ProbeTransfer> _readTransfer(
  Future<ProbeTransfer> Function() read,
) async {
  try {
    return await read();
  } catch (error) {
    return ProbeTransfer(bytes: 0, millis: 0, error: shortProbeError(error));
  }
}

String _size(int bytes) {
  if (bytes < 1000) return '$bytes B';
  if (bytes < 1000000) return '${(bytes / 1000).toStringAsFixed(0)} kB';
  return '${(bytes / 1000000).toStringAsFixed(1)} MB';
}

String shortProbeError(Object error) {
  var text = error.toString().split('\n').first.trim();
  for (final prefix in [
    'SocketException: ',
    'HandshakeException: ',
    'HttpException: ',
    'Exception: ',
  ]) {
    if (text.startsWith(prefix)) {
      text = text.substring(prefix.length).trim();
      break;
    }
  }
  if (text.isEmpty) return 'Failed';
  if (text.length <= 80) return text;
  return '${text.substring(0, 77)}...';
}

class IoProbeLink implements ProbeLink {
  const IoProbeLink();

  @override
  Future<List<String>> lookup(String host, Duration budget) async {
    final addresses = await InternetAddress.lookup(host).timeout(budget);
    if (addresses.isEmpty) throw const SocketException('No address');
    return [for (final address in addresses) address.address];
  }

  @override
  Future<void> connect(String host, int port, Duration budget) async {
    final socket = await Socket.connect(host, port, timeout: budget);
    await socket.close();
  }

  @override
  Future<ProbeTransfer> download(Uri uri, Duration budget) {
    return _exchange(budget, (client) async {
      final request = await client.getUrl(uri);
      return request.close();
    });
  }

  @override
  Future<ProbeTransfer> upload(Uri uri, Uint8List body, Duration budget) {
    return _exchange(budget, (client) async {
      final request = await client.postUrl(uri);
      request.contentLength = body.length;
      request.add(body);
      return request.close();
    }, sent: body.length);
  }
}

Future<ProbeTransfer> _exchange(
  Duration budget,
  Future<HttpClientResponse> Function(HttpClient client) open, {
  int sent = 0,
}) async {
  final client = HttpClient();
  client.connectionTimeout = const Duration(seconds: 8);
  final watch = Stopwatch()..start();
  try {
    final response = await open(client).timeout(budget);
    if (response.statusCode < 200 || response.statusCode >= 300) {
      await response.drain<void>();
      return ProbeTransfer(
        bytes: 0,
        millis: watch.elapsedMilliseconds,
        error: 'HTTP ${response.statusCode}',
      );
    }
    var received = 0;
    await for (final chunk in response.timeout(budget)) {
      received += chunk.length;
      if (watch.elapsed > budget) break;
    }
    final bytes = sent > 0 ? sent : received;
    return ProbeTransfer(
      bytes: bytes,
      millis: watch.elapsedMilliseconds,
      error: bytes == 0 ? 'No data' : '',
    );
  } on TimeoutException {
    return ProbeTransfer(
      bytes: 0,
      millis: watch.elapsedMilliseconds,
      error: 'Timed out',
    );
  } catch (error) {
    return ProbeTransfer(
      bytes: 0,
      millis: watch.elapsedMilliseconds,
      error: shortProbeError(error),
    );
  } finally {
    client.close(force: true);
  }
}
