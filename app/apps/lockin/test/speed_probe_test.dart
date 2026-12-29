import 'dart:io';
import 'dart:typed_data';

import 'package:flutter_test/flutter_test.dart';
import 'package:lockin/network/speed_probe.dart';
import 'package:lockin_ui/lockin_ui.dart';

void main() {
  test('a live probe records latency and which checks failed', () async {
    final updates = <SpeedReport>[];
    final report = await SpeedProbe(link: _FakeLink())
        .run(start: routeReport(_view), onUpdate: updates.add);

    expect(report.running, isFalse);
    expect(report.latencyMs, inInclusiveRange(40, 500));
    expect(report.downBps, closeTo(40000000, 1));
    expect(report.upBps, closeTo(8000000, 1));
    expect(_mark(report, 'Capture'), SpeedMark.ok);
    expect(_mark(report, 'Peer'), SpeedMark.ok);
    expect(_mark(report, 'Resolver'), SpeedMark.fail);
    expect(_mark(report, 'DNS lookup'), SpeedMark.ok);
    expect(_detail(report, 'DNS lookup'), '93.184.216.34');
    expect(_mark(report, 'IPv4'), SpeedMark.ok);
    expect(_mark(report, 'IPv6'), SpeedMark.fail);
    expect(_detail(report, 'IPv6'), contains('unreachable'));
    expect(_mark(report, 'Download'), SpeedMark.ok);
    expect(_mark(report, 'Upload'), SpeedMark.ok);
    expect(updates.first.running, isTrue);
    expect(updates.last.running, isFalse);
  });

  test(
    'a thrown transfer is a failed check and the run still finishes',
    () async {
      final report = await SpeedProbe(link: _ThrowingLink())
          .run(start: routeReport(_view), onUpdate: (_) {});

      expect(report.running, isFalse);
      expect(_mark(report, 'Download'), SpeedMark.fail);
      expect(_detail(report, 'Download'), 'download failed');
      expect(report.downBps == null || report.downBps == 0, isTrue);
    },
  );

  test('a route with no IPv6 address is a note, not a failed socket', () async {
    final report = await SpeedProbe(link: _V4Only())
        .run(start: routeReport(_view), onUpdate: (_) {});

    expect(_mark(report, 'IPv4'), SpeedMark.ok);
    expect(_mark(report, 'IPv6'), SpeedMark.note);
    expect(_detail(report, 'IPv6'), 'No IPv6 address');
    expect(report.latencyMs, inInclusiveRange(40, 500));
  });

  test('peer and resolver marks follow the status line', () {
    expect(peerMark('Peer contacted'), SpeedMark.ok);
    expect(peerMark('Lost'), SpeedMark.fail);
    expect(peerMark('Historical'), SpeedMark.note);
    expect(resolverMark('DNS ready'), SpeedMark.ok);
    expect(resolverMark('DNS not in use'), SpeedMark.ok);
    expect(resolverMark('DNS unavailable'), SpeedMark.fail);
    expect(resolverMark('Unknown'), SpeedMark.note);
    expect(shortProbeError('line one\nline two'), 'line one');
  });
}

SpeedMark _mark(SpeedReport report, String title) {
  return report.checks.firstWhere((check) => check.title == title).mark;
}

String _detail(SpeedReport report, String title) {
  return report.checks.firstWhere((check) => check.title == title).detail;
}

const _view = NetworkHomeView(
  up: true,
  activeName: 'Surfshark Toronto',
  endpoint: '203.0.113.10:51820',
  modeLabel: 'Full VPN',
  upstreamConnected: true,
  degradedReason: '',
  privateDnsDegraded: false,
  lockdown: true,
  traffic: [],
  power: VpnPower(running: true),
  peer: 'Peer contacted',
  dns: 'DNS unavailable',
);

class _FakeLink implements ProbeLink {
  @override
  Future<List<String>> lookup(String host, Duration budget) async {
    if (host == speedHost) {
      return const ['93.184.216.34', '2606:4700::1'];
    }
    return const ['93.184.216.34'];
  }

  @override
  Future<void> connect(String host, int port, Duration budget) async {
    if (host.contains(':')) {
      throw const SocketException('Network is unreachable');
    }
    await Future<void>.delayed(const Duration(milliseconds: 40));
  }

  @override
  Future<ProbeTransfer> download(Uri uri, Duration budget) async {
    return const ProbeTransfer(bytes: 4000000, millis: 800);
  }

  @override
  Future<ProbeTransfer> upload(Uri uri, Uint8List body, Duration budget) async {
    return const ProbeTransfer(bytes: 1000000, millis: 1000);
  }
}

class _V4Only extends _FakeLink {
  @override
  Future<List<String>> lookup(String host, Duration budget) async {
    return const ['93.184.216.34'];
  }
}

class _ThrowingLink extends _FakeLink {
  @override
  Future<ProbeTransfer> download(Uri uri, Duration budget) async {
    throw Exception('download failed');
  }
}
