import 'dart:async';
import 'dart:typed_data';

import 'package:fixnum/fixnum.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:grpc/grpc.dart';
import 'package:lockin/relay/client.dart';
import 'package:lockin/relay/daemon_relay_connector.dart';
import 'package:lockin_proto/lockin_proto.dart';

void main() {
  test('linux production origin uses the daemon pipe', () {
    expect(
      relayUsesDaemon(
        host: 'lockin.poplabs.dev',
        port: 443,
        linuxDesktop: true,
      ),
      isTrue,
    );
    expect(
      relayUsesDaemon(
        host: 'Lockin.PopLabs.dev',
        port: 443,
        linuxDesktop: true,
      ),
      isTrue,
    );
    expect(
      relayChannel('lockin.poplabs.dev', 443, tls: true, linuxDesktop: true),
      isA<ClientTransportConnectorChannel>(),
    );
    expect(
      authorChannel('https://lockin.poplabs.dev', linuxDesktop: true),
      isA<ClientTransportConnectorChannel>(),
    );
  });

  test('mac production origin uses the daemon pipe', () {
    expect(
      relayUsesDaemon(
        host: 'lockin.poplabs.dev',
        port: 443,
        linuxDesktop: false,
        macDesktop: true,
      ),
      isTrue,
    );
    expect(
      relayChannel(
        'lockin.poplabs.dev',
        443,
        tls: true,
        linuxDesktop: false,
        macDesktop: true,
      ),
      isA<ClientTransportConnectorChannel>(),
    );
  });

  test('android, loopback, and other hosts stay direct', () {
    expect(
      relayUsesDaemon(
        host: 'lockin.poplabs.dev',
        port: 443,
        linuxDesktop: false,
      ),
      isFalse,
    );
    expect(
      relayUsesDaemon(host: '127.0.0.1', port: 443, linuxDesktop: true),
      isFalse,
    );
    expect(
      relayUsesDaemon(
        host: 'lockin.poplabs.dev',
        port: 8790,
        linuxDesktop: true,
      ),
      isFalse,
    );
    expect(
      relayUsesDaemon(host: 'github.com', port: 443, linuxDesktop: true),
      isFalse,
    );
    expect(
      relayChannel('127.0.0.1', 8790, linuxDesktop: true),
      isNot(isA<ClientTransportConnectorChannel>()),
    );
    expect(
      authorChannel('127.0.0.1:8791', linuxDesktop: true),
      isNot(isA<ClientTransportConnectorChannel>()),
    );
  });

  test(
    'a relay call is forwarded without a host and returned as gRPC',
    () async {
      final fake = _FakeRelay();
      final channel = relayChannel(
        'lockin.poplabs.dev',
        443,
        tls: true,
        linuxDesktop: true,
        transport: fake,
      );
      addTearDown(channel.shutdown);
      final health = await RelayServiceClient(channel).health(
        HealthRequest(),
        options: CallOptions(timeout: const Duration(seconds: 3)),
      );
      expect(health.version, '9');
      final request = fake.calls.single;
      expect(request.method, 'POST');
      expect(request.path, '/lockin.relay.v1.RelayService/Health');
      expect(request.headers['content-type'], 'application/grpc');
      expect(request.headers.containsKey('host'), isFalse);
      expect(request.headers.containsKey(':authority'), isFalse);
      expect(request.headers.containsKey(':path'), isFalse);
    },
  );

  test(
    'WatchAccount uses the streaming relay and stops with the stream',
    () async {
      final fake = _FakeRelay();
      final channel = relayChannel(
        'lockin.poplabs.dev',
        443,
        tls: true,
        linuxDesktop: true,
        transport: fake,
      );
      addTearDown(channel.shutdown);
      final events = await SyncServiceClient(channel)
          .watchAccount(
            WatchAccountRequest(),
            options: CallOptions(timeout: const Duration(seconds: 3)),
          )
          .toList();
      expect(events, hasLength(1));
      expect(events.single.namespace, 'profile');
      expect(events.single.version, Int64(4));
      expect(fake.calls.single.path, daemonRelayWatchPath);
      expect(fake.watched, isTrue);
    },
  );

  test('a daemon failure fails the call', () async {
    final channel = relayChannel(
      'lockin.poplabs.dev',
      443,
      tls: true,
      linuxDesktop: true,
      transport: _FakeRelay(fail: true),
    );
    addTearDown(channel.shutdown);
    expect(
      RelayServiceClient(channel).health(HealthRequest()),
      throwsA(
        isA<GrpcError>().having(
          (error) => error.code,
          'code',
          StatusCode.unavailable,
        ),
      ),
    );
  });
}

class _FakeRelay implements DaemonRelayTransport {
  _FakeRelay({this.fail = false});

  final bool fail;
  final calls = <RelayCallRequest>[];
  var watched = false;

  @override
  Future<RelayCallResponse> relayCall(RelayCallRequest request) async {
    calls.add(request);
    if (fail) throw GrpcError.unavailable('Lock-In daemon is unreachable');
    return RelayCallResponse(
      httpStatus: 200,
      headers: {'content-type': 'application/grpc', 'grpc-status': '0'}.entries,
      body: _grpcFrame(HealthResponse(version: '9').writeToBuffer()),
    );
  }

  @override
  Stream<RelayWatchResponse> relayWatch(RelayWatchRequest request) async* {
    calls.add(
      RelayCallRequest(
        method: request.method,
        path: request.path,
        headers: request.headers.entries,
        body: request.body,
      ),
    );
    watched = true;
    if (fail) throw GrpcError.unavailable('Lock-In daemon is unreachable');
    yield RelayWatchResponse(
      httpStatus: 200,
      headers: {'content-type': 'application/grpc'}.entries,
      data: _grpcFrame(
        WatchAccountResponse(
          namespace: 'profile',
          version: Int64(4),
        ).writeToBuffer(),
      ),
    );
    yield RelayWatchResponse(
      httpStatus: 200,
      headers: {'grpc-status': '0'}.entries,
    );
  }
}

Uint8List _grpcFrame(List<int> message) {
  final out = Uint8List(5 + message.length);
  final len = message.length;
  out[1] = (len >> 24) & 0xff;
  out[2] = (len >> 16) & 0xff;
  out[3] = (len >> 8) & 0xff;
  out[4] = len & 0xff;
  out.setRange(5, out.length, message);
  return out;
}
