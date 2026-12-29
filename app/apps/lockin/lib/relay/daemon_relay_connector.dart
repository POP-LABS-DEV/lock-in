import 'dart:async';
import 'dart:convert';
import 'dart:typed_data';

import 'package:grpc/grpc.dart';
// grpc.dart does not export the HTTP/2 stream types this pipe needs.
// ignore: depend_on_referenced_packages
import 'package:http2/transport.dart';
import 'package:lockin_enforcer/lockin_enforcer.dart';
import 'package:lockin_proto/lockin_proto.dart';

/// Headers lockind will forward. Anything else is dropped before the call.
const daemonRelayHeaders = <String>{
  'authorization',
  'content-type',
  'grpc-accept-encoding',
  'grpc-encoding',
  'grpc-message',
  'grpc-status',
  'grpc-timeout',
  'te',
  'user-agent',
};

const daemonRelayWatchPath = '/lockin.relay.v1.SyncService/WatchAccount';

const _maxRequestBytes = 2 * 1024 * 1024;

/// The daemon half of a Lock-In relay call. Tests substitute a fake.
abstract class DaemonRelayTransport {
  Future<RelayCallResponse> relayCall(RelayCallRequest request);
  Stream<RelayWatchResponse> relayWatch(RelayWatchRequest request);
}

class LinuxDaemonRelayTransport implements DaemonRelayTransport {
  const LinuxDaemonRelayTransport();

  @override
  Future<RelayCallResponse> relayCall(RelayCallRequest request) {
    return DesktopDaemonClient.instance.relayCall(request);
  }

  @override
  Stream<RelayWatchResponse> relayWatch(RelayWatchRequest request) {
    return DesktopDaemonClient.instance.relayWatch(request);
  }
}

class MacDaemonRelayTransport implements DaemonRelayTransport {
  const MacDaemonRelayTransport();

  @override
  Future<RelayCallResponse> relayCall(RelayCallRequest request) {
    return MacDaemonClient.instance.relayCall(request);
  }

  @override
  Stream<RelayWatchResponse> relayWatch(RelayWatchRequest request) {
    return MacDaemonClient.instance.relayWatch(request);
  }
}

DaemonRelayTransport defaultDaemonRelayTransport() {
  if (isMacOSHost) return const MacDaemonRelayTransport();
  return const LinuxDaemonRelayTransport();
}

/// Speaks gRPC to lockind [DaemonService.relayCall] and [DaemonService.relayWatch].
///
/// The Flutter client sees a normal HTTP/2 connection. Each stream is read
/// here and handed to the daemon, which dials https://lockin.poplabs.dev:443
/// on a marked socket. This pipe has no WAN dial of its own.
class DaemonRelayConnector implements ClientTransportConnector {
  DaemonRelayConnector({DaemonRelayTransport? transport})
    : _transport = transport ?? defaultDaemonRelayTransport();

  final DaemonRelayTransport _transport;
  final Completer<void> _done = Completer<void>();
  ClientTransportConnection? _client;
  ServerTransportConnection? _server;

  @override
  String get authority => 'lockin.poplabs.dev:443';

  @override
  Future<void> get done => _done.future;

  @override
  Future<ClientTransportConnection> connect() async {
    final toServer = StreamController<List<int>>();
    final toClient = StreamController<List<int>>();
    final server = ServerTransportConnection.viaStreams(
      toServer.stream,
      toClient.sink,
    );
    final client = ClientTransportConnection.viaStreams(
      toClient.stream,
      toServer.sink,
    );
    _server = server;
    _client = client;
    server.incomingStreams.listen(
      (stream) {
        unawaited(_serve(stream));
      },
      onError: (_) => _complete(),
      onDone: _complete,
    );
    return client;
  }

  @override
  void shutdown() {
    unawaited(_client?.terminate());
    unawaited(_server?.terminate());
    _complete();
  }

  void _complete() {
    if (!_done.isCompleted) _done.complete();
  }

  Future<void> _serve(ServerTransportStream stream) async {
    final headers = <String, String>{};
    final body = BytesBuilder(copy: false);
    var method = 'POST';
    var path = '';
    try {
      await for (final message in stream.incomingMessages) {
        if (message is HeadersStreamMessage) {
          for (final header in message.headers) {
            final name = utf8.decode(header.name);
            final value = utf8.decode(header.value);
            if (name == ':method') {
              method = value;
            } else if (name == ':path') {
              path = value;
            } else if (!name.startsWith(':')) {
              headers[name] = value;
            }
          }
        } else if (message is DataStreamMessage) {
          if (body.length + message.bytes.length > _maxRequestBytes) {
            _fail(stream, StatusCode.resourceExhausted, 'relay body', false);
            return;
          }
          body.add(message.bytes);
        }
      }
    } catch (_) {
      _fail(
        stream,
        StatusCode.unavailable,
        'Lock-In daemon is unreachable',
        false,
      );
      return;
    }

    final safeHeaders = _safeHeaders(headers).entries;
    final bytes = body.toBytes();
    if (path == daemonRelayWatchPath) {
      await _watch(
        stream,
        RelayWatchRequest(
          method: method,
          path: path,
          headers: safeHeaders,
          body: bytes,
        ),
      );
      return;
    }
    await _unary(
      stream,
      RelayCallRequest(
        method: method,
        path: path,
        headers: safeHeaders,
        body: bytes,
      ),
    );
  }

  Future<void> _unary(
    ServerTransportStream stream,
    RelayCallRequest request,
  ) async {
    try {
      final response = await _transport.relayCall(request);
      _writeResponse(
        stream,
        httpStatus: response.httpStatus,
        headers: response.headers,
        body: response.body,
      );
    } catch (error) {
      _fail(stream, _code(error), _message(error), false);
    }
  }

  Future<void> _watch(
    ServerTransportStream stream,
    RelayWatchRequest request,
  ) async {
    var opened = false;
    var finished = false;
    final done = Completer<void>();
    StreamSubscription<RelayWatchResponse>? subscription;
    stream.onTerminated = (_) {
      scheduleMicrotask(() => subscription?.cancel());
      if (!done.isCompleted) done.complete();
    };
    try {
      subscription = _transport
          .relayWatch(request)
          .listen(
            (chunk) {
              if (finished || done.isCompleted) return;
              try {
                final headers = chunk.headers;
                if (!opened) {
                  _sendInitial(stream, chunk.httpStatus, headers);
                  opened = true;
                }
                if (chunk.data.isNotEmpty) {
                  stream.sendData(chunk.data);
                }
                if (_hasGrpcStatus(headers)) {
                  _sendTrailers(stream, headers);
                  finished = true;
                  if (!done.isCompleted) done.complete();
                  scheduleMicrotask(() => subscription?.cancel());
                }
              } catch (error) {
                if (!done.isCompleted) done.completeError(error);
              }
            },
            onError: (Object error) {
              if (!done.isCompleted) done.completeError(error);
            },
            onDone: () {
              if (!done.isCompleted) done.complete();
            },
          );
      await done.future;
      if (!finished) {
        if (!opened) _sendInitial(stream, 200, const {});
        _sendTrailers(stream, const {'grpc-status': '0'});
      }
    } catch (error) {
      _fail(stream, _code(error), _message(error), opened);
    }
  }

  void _writeResponse(
    ServerTransportStream stream, {
    required int httpStatus,
    required Map<String, String> headers,
    required List<int> body,
  }) {
    _sendInitial(stream, httpStatus, headers);
    if (body.isNotEmpty) stream.sendData(body);
    _sendTrailers(stream, headers);
  }

  void _sendInitial(
    ServerTransportStream stream,
    int httpStatus,
    Map<String, String> headers,
  ) {
    final status = httpStatus == 0 ? 200 : httpStatus;
    final out = <Header>[Header.ascii(':status', '$status')];
    final contentType = _header(headers, 'content-type');
    out.add(Header.ascii('content-type', contentType ?? 'application/grpc'));
    final encoding = _header(headers, 'grpc-encoding');
    if (encoding != null) out.add(Header.ascii('grpc-encoding', encoding));
    stream.sendHeaders(out);
  }

  void _sendTrailers(
    ServerTransportStream stream,
    Map<String, String> headers,
  ) {
    final status = _header(headers, 'grpc-status') ?? '0';
    final trailers = <Header>[Header.ascii('grpc-status', status)];
    final message = _header(headers, 'grpc-message');
    if (message != null && message.isNotEmpty) {
      trailers.add(Header.ascii('grpc-message', message));
    }
    stream.sendHeaders(trailers, endStream: true);
  }

  void _fail(
    ServerTransportStream stream,
    int code,
    String message,
    bool headersSent,
  ) {
    final safe = message.replaceAll(RegExp(r'[\r\n\u0000]'), ' ');
    try {
      if (!headersSent) {
        stream.sendHeaders([
          Header.ascii(':status', '200'),
          Header.ascii('content-type', 'application/grpc'),
        ]);
      }
      stream.sendHeaders([
        Header.ascii('grpc-status', '$code'),
        Header.ascii('grpc-message', Uri.encodeComponent(safe)),
      ], endStream: true);
    } catch (_) {
      stream.terminate();
    }
  }
}

Map<String, String> _safeHeaders(Map<String, String> raw) {
  final out = <String, String>{};
  raw.forEach((name, value) {
    final key = name.trim().toLowerCase();
    if (!daemonRelayHeaders.contains(key)) return;
    if (value.length > 8 * 1024) return;
    if (value.contains('\n') ||
        value.contains('\r') ||
        value.contains('\x00')) {
      return;
    }
    out[key] = value;
  });
  return out;
}

bool _hasGrpcStatus(Map<String, String> headers) =>
    _header(headers, 'grpc-status') != null;

String? _header(Map<String, String> headers, String name) {
  for (final entry in headers.entries) {
    if (entry.key.toLowerCase() == name) return entry.value;
  }
  return null;
}

int _code(Object error) =>
    error is GrpcError ? error.code : StatusCode.unavailable;

String _message(Object error) {
  if (error is GrpcError) {
    final text = error.message?.trim();
    if (text != null && text.isNotEmpty) return text;
  }
  return 'Lock-In daemon is unreachable';
}
