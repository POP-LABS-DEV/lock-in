import 'dart:async';
import 'dart:io' as io;

import 'package:grpc/grpc.dart';
// grpc.dart does not export ClientTransportConnection; http2 is pulled in by
// grpc and the connector signature needs the type.
// ignore: depend_on_referenced_packages
import 'package:http2/transport.dart' show ClientTransportConnection;

/// First success wins. [first] starts immediately. [second] starts after
/// [secondDelay] (at most one second) if [first] has not succeeded, or sooner
/// if [first] has already failed. A later success is handed to [drop].
Future<T> firstResponsive<T>({
  required Future<T> Function() first,
  required Future<T> Function() second,
  Duration secondDelay = const Duration(milliseconds: 250),
  required void Function(T loser) drop,
}) {
  return _Race<T>(
    second: second,
    delay: _boundedDelay(secondDelay),
    drop: drop,
  ).start(first);
}

class _Race<T> {
  _Race({required this._second, required this._delay, required this._drop});

  final Future<T> Function() _second;
  final Duration _delay;
  final void Function(T loser) _drop;
  final Completer<T> _done = Completer<T>();
  Timer? _timer;
  var _settled = false;
  var _secondStarted = false;
  var _outstanding = 0;
  Object? _lastError;
  StackTrace? _lastStack;

  Future<T> start(Future<T> Function() first) {
    _launch(first);
    if (!_settled && !_secondStarted) {
      _timer = Timer(_delay, _startSecond);
    }
    return _done.future;
  }

  void _startSecond() {
    if (_settled || _secondStarted) return;
    _secondStarted = true;
    _timer?.cancel();
    _launch(_second);
  }

  void _launch(Future<T> Function() attempt) {
    _outstanding++;
    final Future<T> future;
    try {
      future = attempt();
    } catch (error, stack) {
      _fail(error, stack);
      return;
    }
    unawaited(future.then(_succeed, onError: _fail));
  }

  void _succeed(T value) {
    _outstanding--;
    if (_settled) {
      try {
        _drop(value);
      } catch (_) {
        // The winner is already delivered. Closing the loser must not replace it.
      }
      return;
    }
    _settled = true;
    _timer?.cancel();
    _done.complete(value);
  }

  void _fail(Object error, StackTrace stack) {
    _outstanding--;
    _lastError = error;
    _lastStack = stack;
    if (_settled) return;
    if (!_secondStarted) {
      _startSecond();
      return;
    }
    if (_outstanding == 0) {
      _settled = true;
      _timer?.cancel();
      _done.completeError(
        _lastError ?? StateError('relay connect failed'),
        _lastStack ?? StackTrace.current,
      );
    }
  }
}

Duration _boundedDelay(Duration delay) {
  if (delay.isNegative) return Duration.zero;
  if (delay > const Duration(seconds: 1)) return const Duration(seconds: 1);
  return delay;
}

/// IPv6 name lookup gives up after this, so it cannot sit in front of IPv4.
const Duration v6LookupCap = Duration(milliseconds: 300);

/// IPv4 name lookup gives up after this. A stuck resolver must not use the
/// whole sync call.
const Duration v4LookupCap = Duration(seconds: 1);

/// One address gets this long for connect and TLS. With [v4LookupCap] the
/// dial finishes inside the 5 second sync call.
const Duration connectBudget = Duration(seconds: 3);

/// Looks up IPv4 and IPv6 separately and races [connect] on the first address
/// of each. IPv4 starts immediately. IPv6 starts after [secondDelay], or
/// sooner if IPv4 has already failed. [connect] is the finished socket,
/// including TLS when the caller wraps it there.
Future<T> raceAddressFamilies<T>({
  required Future<List<io.InternetAddress>?> Function() lookupV4,
  required Future<List<io.InternetAddress>?> Function() lookupV6,
  required Future<T> Function(io.InternetAddress address) connect,
  required void Function(T loser) drop,
  Duration ipv4LookupCap = v4LookupCap,
  Duration ipv6LookupCap = v6LookupCap,
  Duration secondDelay = const Duration(milliseconds: 250),
}) {
  final v4 = _capped(lookupV4, ipv4LookupCap);
  final v6 = _capped(lookupV6, ipv6LookupCap);
  return firstResponsive<T>(
    first: () => _connectFirst(v4, connect),
    second: () => _connectFirst(v6, connect),
    secondDelay: secondDelay,
    drop: drop,
  );
}

Future<List<io.InternetAddress>?> _capped(
  Future<List<io.InternetAddress>?> Function() lookup,
  Duration cap,
) {
  final Future<List<io.InternetAddress>?> pending;
  try {
    pending = lookup();
  } catch (_) {
    return Future<List<io.InternetAddress>?>.value();
  }
  return pending.timeout(cap, onTimeout: () => null);
}

Future<T> _connectFirst<T>(
  Future<List<io.InternetAddress>?> lookedUp,
  Future<T> Function(io.InternetAddress address) connect,
) async {
  final addresses = await lookedUp;
  if (addresses == null || addresses.isEmpty) {
    throw StateError('relay address missing');
  }
  return connect(addresses.first);
}

/// The account server rejects a handshake that does not name HTTP/2.
/// This is the same trust store and protocol list gRPC would apply itself.
io.SecurityContext relayTlsContext() {
  final context = ChannelCredentials.secure().securityContext;
  if (context == null) {
    throw StateError('relay tls context missing');
  }
  return context;
}

/// Finishes TLS on [raw]. [onBadCertificate] stays unset for the account
/// server. Tests pass one so a local certificate can prove the handshake
/// names HTTP/2.
Future<io.SecureSocket> secureRelaySocket(
  io.Socket raw,
  String host,
  Duration budget, {
  bool Function(io.X509Certificate certificate)? onBadCertificate,
}) {
  return io.SecureSocket.secure(
    raw,
    host: host,
    context: relayTlsContext(),
    onBadCertificate: onBadCertificate,
  ).timeout(budget);
}

/// Races IPv4 and IPv6 for one hostname. The IPv4 lookup starts immediately
/// and the IPv6 lookup is capped, so a hanging IPv6 answer cannot use the
/// sync call. The race is the finished socket, TLS included. That handshake
/// names HTTP/2, which the account server requires. gRPC uses the socket
/// as-is and does not wrap it a second time.
class HappyEyeballsConnector implements ClientTransportConnector {
  HappyEyeballsConnector({
    required this.host,
    required this.port,
    required this.tls,
    Duration? connectTimeout,
  }) : connectTimeout = connectTimeout ?? Duration(seconds: tls ? 10 : 3);

  final String host;
  final int port;
  final bool tls;
  final Duration connectTimeout;

  io.Socket? _socket;

  @override
  String get authority => port == 443 ? host : '$host:$port';

  @override
  Future<ClientTransportConnection> connect() async {
    final socket = await _open();
    _socket?.destroy();
    _socket = socket;
    return ClientTransportConnection.viaStreams(socket, socket);
  }

  @override
  Future<void> get done => _socket?.done ?? Future<void>.value();

  @override
  void shutdown() {
    _socket?.destroy();
    _socket = null;
  }

  Duration get _budget {
    if (connectTimeout < connectBudget) return connectTimeout;
    return connectBudget;
  }

  Future<io.Socket> _open() {
    return raceAddressFamilies<io.Socket>(
      lookupV4: () => _lookup(io.InternetAddressType.IPv4),
      lookupV6: () => _lookup(io.InternetAddressType.IPv6),
      connect: _openAddress,
      drop: (loser) => loser.destroy(),
    );
  }

  Future<List<io.InternetAddress>?> _lookup(io.InternetAddressType type) async {
    try {
      return await io.InternetAddress.lookup(host, type: type);
    } catch (_) {
      return null;
    }
  }

  Future<io.Socket> _openAddress(io.InternetAddress address) async {
    final budget = _budget;
    final deadline = DateTime.now().add(budget);
    Duration remaining() {
      final left = deadline.difference(DateTime.now());
      if (left <= Duration.zero) {
        throw TimeoutException('relay dial', budget);
      }
      return left;
    }

    final raw = await io.Socket.connect(address, port, timeout: remaining());
    try {
      raw.setOption(io.SocketOption.tcpNoDelay, true);
      if (!tls) return raw;
      return await secureRelaySocket(raw, host, remaining());
    } catch (_) {
      raw.destroy();
      rethrow;
    }
  }
}
