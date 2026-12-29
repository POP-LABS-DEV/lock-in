import 'dart:async';
import 'dart:convert';
import 'dart:io' as io;
import 'dart:typed_data';

import 'package:grpc/grpc.dart';
// grpc.dart does not export ClientTransportConnection; http2 is pulled in by
// grpc and the connector signature needs the type.
// ignore: depend_on_referenced_packages
import 'package:http2/transport.dart' show ClientTransportConnection;

/// SOCKS5 dialer (RFC 1928). The relay dial no longer calls this.
///
/// Retired: Android reached a 100.x address through TailSocks on 127.0.0.1:1055.
/// Production dials `https://lockin.poplabs.dev` directly.
/// grpc only exposes the socket it should talk over as
/// [ClientTransportConnector], which makes the handshake ours to run.
class Socks5TransportConnector implements ClientTransportConnector {
  Socks5TransportConnector({
    required this.targetHost,
    required this.targetPort,
    this.proxyHost = '127.0.0.1',
    this.proxyPort = 1055,
    this.timeout = const Duration(seconds: 5),
  });

  final String targetHost;
  final int targetPort;
  final String proxyHost;
  final int proxyPort;
  final Duration timeout;

  io.Socket? _socket;

  @override
  String get authority => '$targetHost:$targetPort';

  @override
  Future<ClientTransportConnection> connect() async {
    final socket = await io.Socket.connect(
      proxyHost,
      proxyPort,
      timeout: timeout,
    );
    socket.setOption(io.SocketOption.tcpNoDelay, true);
    final downstream = StreamController<List<int>>();
    final reader = _HandshakeReader(socket, downstream, timeout);
    try {
      socket.add(const [0x05, 0x01, 0x00]);
      final methods = await reader.read(2);
      if (methods[0] != 0x05 || methods[1] != 0x00) {
        throw StateError('relay proxy wants authentication');
      }
      socket.add(_connectRequest());
      final reply = await _readReply(reader);
      if (reply[1] != 0x00) {
        throw StateError('relay proxy refused $targetHost:$targetPort');
      }
      reader.handoff();
    } catch (_) {
      socket.destroy();
      unawaited(downstream.close());
      rethrow;
    }
    _socket?.destroy();
    _socket = socket;
    return ClientTransportConnection.viaStreams(downstream.stream, socket);
  }

  @override
  Future<void> get done => _socket?.done ?? Future<void>.value();

  @override
  void shutdown() {
    _socket?.destroy();
    _socket = null;
  }

  List<int> _connectRequest() {
    final request = BytesBuilder();
    request.add(const [0x05, 0x01, 0x00]);
    final address = io.InternetAddress.tryParse(targetHost);
    if (address == null) {
      final host = utf8.encode(targetHost);
      request.add([0x03, host.length]);
      request.add(host);
    } else {
      request.add([address.type == io.InternetAddressType.IPv4 ? 0x01 : 0x04]);
      request.add(address.rawAddress);
    }
    request.add([(targetPort >> 8) & 0xff, targetPort & 0xff]);
    return request.takeBytes();
  }

  Future<Uint8List> _readReply(_HandshakeReader reader) async {
    final head = await reader.read(4);
    if (head[0] != 0x05) throw StateError('relay proxy reply');
    var addressBytes = 4;
    if (head[3] == 0x03) {
      addressBytes = (await reader.read(1))[0];
    } else if (head[3] == 0x04) {
      addressBytes = 16;
    } else if (head[3] != 0x01) {
      throw StateError('relay proxy reply address type');
    }
    await reader.read(addressBytes + 2);
    return head;
  }
}

/// Buffers SOCKS5 handshake reads on a single socket subscription, then forwards
/// any coalesced trailing bytes and all subsequent chunks straight to gRPC.
class _HandshakeReader {
  _HandshakeReader(io.Socket socket, this._downstream, this._timeout) {
    socket.listen(
      (chunk) {
        if (_handedOff) {
          _downstream.add(chunk);
          return;
        }
        _buffer.addAll(chunk);
        _wake();
      },
      onError: (Object error, StackTrace stack) {
        if (_handedOff) {
          _downstream.addError(error, stack);
          return;
        }
        _error = error;
        _stack = stack;
        _wake();
      },
      onDone: () {
        if (_handedOff) {
          unawaited(_downstream.close());
          return;
        }
        _closed = true;
        _wake();
      },
    );
  }

  final StreamController<List<int>> _downstream;
  final Duration _timeout;
  final _buffer = <int>[];
  Completer<void>? _waiter;
  Object? _error;
  StackTrace? _stack;
  var _closed = false;
  var _handedOff = false;

  void _wake() {
    final waiter = _waiter;
    if (waiter != null && !waiter.isCompleted) {
      _waiter = null;
      waiter.complete();
    }
  }

  Future<Uint8List> read(int count) async {
    final deadline = DateTime.now().add(_timeout);
    while (_buffer.length < count) {
      if (_error != null) {
        Error.throwWithStackTrace(_error!, _stack ?? StackTrace.current);
      }
      if (_closed) {
        throw StateError('relay proxy closed the connection');
      }
      final remaining = deadline.difference(DateTime.now());
      if (remaining <= Duration.zero) {
        throw TimeoutException('relay proxy handshake timed out', _timeout);
      }
      final waiter = Completer<void>();
      _waiter = waiter;
      await waiter.future.timeout(remaining);
    }
    final out = Uint8List.fromList(_buffer.sublist(0, count));
    _buffer.removeRange(0, count);
    return out;
  }

  void handoff() {
    _handedOff = true;
    if (_buffer.isNotEmpty) {
      _downstream.add(Uint8List.fromList(_buffer));
      _buffer.clear();
    }
    if (_error != null) {
      _downstream.addError(_error!, _stack);
    }
    if (_closed) {
      unawaited(_downstream.close());
    }
  }
}
