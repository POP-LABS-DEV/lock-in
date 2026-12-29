import 'dart:async';
import 'dart:io';
import 'dart:typed_data';

import 'package:flutter_test/flutter_test.dart';
import 'package:lockin/relay/socks5_connector.dart';

/// A loopback SOCKS5 proxy that answers the handshake and records the target.
class _FakeProxy {
  _FakeProxy({this.replyCode = 0x00, this.splitReply = false});

  final int replyCode;
  final bool splitReply;

  late final int port;
  final greeting = <int>[];
  String? targetHost;
  int? targetPort;

  ServerSocket? _server;
  final _clients = <Socket>[];

  Future<void> start() async {
    final server = await ServerSocket.bind(InternetAddress.loopbackIPv4, 0);
    _server = server;
    port = server.port;
    server.listen(_serve);
  }

  Future<void> stop() async {
    for (final client in _clients) {
      await client.close();
    }
    await _server?.close();
  }

  Future<void> _serve(Socket socket) async {
    _clients.add(socket);
    final reader = _Reader(socket);
    greeting.addAll(await reader.read(3));
    socket.add(const [0x05, 0x00]);

    final head = await reader.read(4);
    var addressBytes = 4;
    if (head[3] == 0x03) addressBytes = (await reader.read(1))[0];
    final address = await reader.read(addressBytes);
    final port = await reader.read(2);
    targetHost = head[3] == 0x03
        ? String.fromCharCodes(address)
        : address.join('.');
    targetPort = (port[0] << 8) | port[1];

    final reply = <int>[0x05, replyCode, 0x00, 0x01, 127, 0, 0, 1, 0, 8790];
    if (splitReply) {
      socket.add(reply.sublist(0, 3));
      await Future<void>.delayed(const Duration(milliseconds: 20));
      socket.add(reply.sublist(3));
    } else {
      socket.add(reply);
    }
  }
}

/// Buffers reads so a request split across packets still arrives whole.
class _Reader {
  _Reader(Socket socket) : _chunks = StreamIterator<Uint8List>(socket);

  final StreamIterator<Uint8List> _chunks;
  final _buffer = <int>[];

  Future<Uint8List> read(int count) async {
    while (_buffer.length < count) {
      if (!await _chunks.moveNext()) throw StateError('proxy closed');
      _buffer.addAll(_chunks.current);
    }
    final out = Uint8List.fromList(_buffer.sublist(0, count));
    _buffer.removeRange(0, count);
    return out;
  }
}

Socks5TransportConnector _connector(int port) {
  return Socks5TransportConnector(
    targetHost: '203.0.113.10',
    targetPort: 8790,
    proxyHost: '127.0.0.1',
    proxyPort: port,
  );
}

void main() {
  test('a no-auth proxy hands over the connection to an IPv4 target', () async {
    final proxy = _FakeProxy();
    await proxy.start();
    final connector = _connector(proxy.port);
    try {
      final connection = await connector.connect();
      expect(proxy.greeting, [0x05, 0x01, 0x00]);
      expect(proxy.targetHost, '203.0.113.10');
      expect(proxy.targetPort, 8790);
      expect(connection.isOpen, isTrue);
    } finally {
      connector.shutdown();
      await proxy.stop();
    }
  });

  test('a refused connection throws', () async {
    final proxy = _FakeProxy(replyCode: 0x05);
    await proxy.start();
    final connector = _connector(proxy.port);
    try {
      await expectLater(connector.connect(), throwsStateError);
    } finally {
      await proxy.stop();
    }
  });

  test('a reply split across packets still completes the handshake', () async {
    final proxy = _FakeProxy(splitReply: true);
    await proxy.start();
    final connector = _connector(proxy.port);
    try {
      final connection = await connector.connect();
      expect(proxy.targetHost, '203.0.113.10');
      expect(proxy.targetPort, 8790);
      expect(connection.isOpen, isTrue);
    } finally {
      connector.shutdown();
      await proxy.stop();
    }
  });

  test(
    'can reconnect cleanly after shutdown without LateInitializationError',
    () async {
      final proxy = _FakeProxy();
      await proxy.start();
      final connector = _connector(proxy.port);
      try {
        final first = await connector.connect();
        expect(first.isOpen, isTrue);
        connector.shutdown();
        await connector.done;

        final second = await connector.connect();
        expect(second.isOpen, isTrue);
        expect(proxy._clients.length, 2);
      } finally {
        connector.shutdown();
        await proxy.stop();
      }
    },
  );
}
