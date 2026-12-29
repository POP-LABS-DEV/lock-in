import 'dart:async';
import 'dart:io' as io;

// flutter_test does not export the fake clock. fake_async is already in the
// test graph via flutter_test.
// ignore: depend_on_referenced_packages
import 'package:fake_async/fake_async.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:grpc/grpc.dart';
import 'package:lockin/relay/client.dart';
import 'package:lockin/relay/daemon_relay_connector.dart';
import 'package:lockin/relay/happy_eyeballs.dart';

void main() {
  test('a hanging v6 attempt loses to v4 started after 250ms', () {
    fakeAsync((async) {
      var v4Started = false;
      String? winner;
      unawaited(
        firstResponsive<String>(
          first: () => Completer<String>().future,
          second: () {
            v4Started = true;
            return Future<String>.delayed(
              const Duration(milliseconds: 300),
              () => 'v4',
            );
          },
          drop: (_) {},
        ).then((value) => winner = value),
      );
      async.elapse(const Duration(milliseconds: 249));
      expect(v4Started, isFalse);
      async.elapse(const Duration(milliseconds: 1));
      expect(v4Started, isTrue);
      async.elapse(const Duration(milliseconds: 300));
      expect(winner, 'v4');
    });
  });

  test('a fast first attempt does not start the second', () {
    fakeAsync((async) {
      var secondCalled = false;
      String? winner;
      unawaited(
        firstResponsive<String>(
          first: () => Future<String>.delayed(
            const Duration(milliseconds: 10),
            () => 'v6',
          ),
          second: () {
            secondCalled = true;
            return Future<String>.value('v4');
          },
          drop: (_) {},
        ).then((value) => winner = value),
      );
      async.elapse(const Duration(milliseconds: 10));
      expect(winner, 'v6');
      expect(secondCalled, isFalse);
      async.elapse(const Duration(seconds: 1));
      expect(secondCalled, isFalse);
    });
  });

  test('both failures surface the last error', () {
    fakeAsync((async) {
      Object? seen;
      unawaited(
        firstResponsive<String>(
          first: () => Future<String>.error(StateError('v6')),
          second: () => Future<String>.error(StateError('v4')),
          drop: (_) {},
        ).then<void>(
          (_) => fail('expected an error'),
          onError: (Object error) => seen = error,
        ),
      );
      async.elapse(const Duration(milliseconds: 250));
      expect(
        seen,
        isA<StateError>().having((error) => error.message, 'message', 'v4'),
      );
    });
  });

  test('the slower success is closed', () {
    fakeAsync((async) {
      final dropped = <String>[];
      String? winner;
      unawaited(
        firstResponsive<String>(
          first: () => Future<String>.delayed(
            const Duration(milliseconds: 400),
            () => 'v6',
          ),
          second: () => Future<String>.delayed(
            const Duration(milliseconds: 50),
            () => 'v4',
          ),
          drop: dropped.add,
        ).then((value) => winner = value),
      );
      async.elapse(const Duration(milliseconds: 300));
      expect(winner, 'v4');
      expect(dropped, isEmpty);
      async.elapse(const Duration(milliseconds: 100));
      expect(dropped, ['v6']);
    });
  });

  test('an unfinished ipv6 lookup does not hold up ipv4', () {
    fakeAsync((async) {
      final hung = Completer<List<io.InternetAddress>?>();
      final connected = <String>[];
      String? winner;
      unawaited(
        raceAddressFamilies<String>(
          lookupV4: () => Future<List<io.InternetAddress>?>.value([
            io.InternetAddress.tryParse('1.1.1.1')!,
          ]),
          lookupV6: () => hung.future,
          connect: (address) async {
            connected.add(address.address);
            return 'ready:${address.address}';
          },
          drop: (_) {},
        ).then((value) => winner = value),
      );
      async.elapse(Duration.zero);
      expect(connected, ['1.1.1.1']);
      expect(winner, 'ready:1.1.1.1');
      async.elapse(v6LookupCap);
      expect(connected, ['1.1.1.1']);
    });
  });

  test('a public hostname dials through Happy Eyeballs', () {
    final channel = relayChannel(
      'lockin.poplabs.dev',
      443,
      tls: true,
      linuxDesktop: false,
    );
    addTearDown(channel.shutdown);
    expect(channel, isA<ClientTransportConnectorChannel>());
    final connector =
        (channel as ClientTransportConnectorChannel).transportConnector;
    expect(connector, isA<HappyEyeballsConnector>());
    expect(connector.authority, 'lockin.poplabs.dev');
  });

  test('an IP literal stays on the plain grpc channel', () {
    final channel = relayChannel('127.0.0.1', 8790);
    addTearDown(channel.shutdown);
    expect(channel, isNot(isA<ClientTransportConnectorChannel>()));
  });

  test('linux desktop production stays on the daemon pipe', () {
    final channel = relayChannel(
      'lockin.poplabs.dev',
      443,
      tls: true,
      linuxDesktop: true,
    );
    addTearDown(channel.shutdown);
    expect(channel, isA<ClientTransportConnectorChannel>());
    final connector =
        (channel as ClientTransportConnectorChannel).transportConnector;
    expect(connector, isA<DaemonRelayConnector>());
    expect(connector, isNot(isA<HappyEyeballsConnector>()));
  });

  test('the account handshake names HTTP/2', () async {
    final dir = await io.Directory.systemTemp.createTemp('lockin-relay-tls');
    addTearDown(() => dir.delete(recursive: true));
    final key = io.File('${dir.path}/key.pem');
    final cert = io.File('${dir.path}/cert.pem');
    final made = await io.Process.run('openssl', [
      'req',
      '-x509',
      '-newkey',
      'ec',
      '-pkeyopt',
      'ec_paramgen_curve:prime256v1',
      '-keyout',
      key.path,
      '-out',
      cert.path,
      '-days',
      '1',
      '-nodes',
      '-subj',
      '/CN=localhost',
    ]);
    expect(made.exitCode, 0, reason: '${made.stderr}');
    final serverContext = io.SecurityContext()
      ..useCertificateChain(cert.path)
      ..usePrivateKey(key.path)
      ..setAlpnProtocols(const ['h2'], true);
    final server = await io.SecureServerSocket.bind(
      io.InternetAddress.loopbackIPv4,
      0,
      serverContext,
    );
    addTearDown(server.close);
    final accepted = server.first;
    final raw = await io.Socket.connect(
      io.InternetAddress.loopbackIPv4,
      server.port,
    );
    final client = await secureRelaySocket(
      raw,
      'localhost',
      const Duration(seconds: 3),
      onBadCertificate: (_) => true,
    );
    expect(client.selectedProtocol, 'h2');
    final peer = await accepted;
    expect(peer.selectedProtocol, 'h2');
    client.destroy();
    peer.destroy();
  });
}
