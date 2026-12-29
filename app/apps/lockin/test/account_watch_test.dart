import 'dart:async';

import 'package:flutter_test/flutter_test.dart';
import 'package:grpc/grpc.dart';
import 'package:lockin/buddy/account_watch.dart';
import 'package:lockin/relay/client.dart';
import 'package:lockin_proto/lockin_proto.dart';

void main() {
  test('another device wakes a sync, this device does not', () {
    expect(
      accountChangeNeedsSync(
        fromDeviceId: 'pixel',
        selfDeviceId: 'workstation',
      ),
      isTrue,
    );
    expect(
      accountChangeNeedsSync(
        fromDeviceId: 'workstation',
        selfDeviceId: 'workstation',
      ),
      isFalse,
    );
    expect(
      accountChangeNeedsSync(fromDeviceId: '', selfDeviceId: 'workstation'),
      isTrue,
    );
  });

  test('a dropped account watch waits at most a minute to reconnect', () {
    expect(
      watchReconnectDelay(const Duration(seconds: 1)),
      const Duration(seconds: 2),
    );
    expect(
      watchReconnectDelay(const Duration(seconds: 45)),
      const Duration(minutes: 1),
    );
  });

  test('a stream that fails immediately backs off', () async {
    final attempts = StreamController<Duration>();
    final connections = StreamIterator(attempts.stream);
    final elapsed = Stopwatch()..start();
    final watch = AccountWatch(
      changes: () {
        attempts.add(elapsed.elapsed);
        elapsed.reset();
        return Stream<WatchAccountResponse>.error(StateError('offline'));
      },
      selfDeviceId: () => 'pixel',
      onForeignChange: () {},
    );
    watch.start();
    try {
      expect(await connections.moveNext(), isTrue);
      expect(
        await connections.moveNext().timeout(const Duration(seconds: 5)),
        isTrue,
      );
      expect(connections.current.inMilliseconds, greaterThanOrEqualTo(950));
      expect(
        await connections.moveNext().timeout(const Duration(seconds: 5)),
        isTrue,
      );
      expect(connections.current.inMilliseconds, greaterThanOrEqualTo(1950));
    } finally {
      watch.stop();
      await connections.cancel();
      await attempts.close();
    }
  });

  testWidgets('stopping a watch cancels the active stream', (tester) async {
    var cancellations = 0;
    final stream = StreamController<WatchAccountResponse>(
      onCancel: () => cancellations++,
    );
    final watch = AccountWatch(
      changes: () => stream.stream,
      selfDeviceId: () => 'pixel',
      onForeignChange: () {},
    );
    watch.start();
    watch.start();
    watch.stop();
    await tester.pump();
    expect(cancellations, 1);
    unawaited(stream.close());
  });

  test('the relay watch sends auth without the unary RPC deadline', () async {
    final sync = _WatchService();
    final server = Server.create(services: [_HealthService(), sync]);
    await server.serve(address: '127.0.0.1', port: 0);
    final client = await RelayClient.connect('127.0.0.1:${server.port}');
    try {
      final changes = await client
          .watchAccount('test-token')
          .toList()
          .timeout(const Duration(seconds: 5));
      expect(changes.single.fromDeviceId, 'desktop');
      expect(sync.authorization, 'Bearer test-token');
      expect(sync.deadline, isNull);
    } finally {
      await client.close();
      await server.shutdown();
    }
  });
}

class _HealthService extends RelayServiceBase {
  @override
  Future<HealthResponse> health(
    ServiceCall call,
    HealthRequest request,
  ) async => HealthResponse();
}

class _WatchService extends SyncServiceBase {
  String? authorization;
  DateTime? deadline;

  @override
  Stream<WatchAccountResponse> watchAccount(
    ServiceCall call,
    WatchAccountRequest request,
  ) async* {
    authorization = call.clientMetadata?['authorization'];
    deadline = call.deadline;
    yield WatchAccountResponse(fromDeviceId: 'desktop');
  }

  @override
  dynamic noSuchMethod(Invocation invocation) => super.noSuchMethod(invocation);
}
