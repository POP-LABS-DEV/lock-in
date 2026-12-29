import 'package:flutter_test/flutter_test.dart';
import 'package:lockin/relay/client.dart';
import 'package:lockin/relay/device_session.dart';

void main() {
  test('the public relay is TLS on 443', () {
    expect(relayAddresses(), [publicRelayAddress]);
    final target = parseRelayAddress(publicRelayAddress);
    expect(target.host, 'lockin.poplabs.dev');
    expect(target.port, 443);
    expect(target.tls, isTrue);
  });

  test('a local relay stays plaintext', () {
    final target = parseRelayAddress('127.0.0.1:8790');
    expect(target.host, '127.0.0.1');
    expect(target.port, 8790);
    expect(target.tls, isFalse);
    final explicit = parseRelayAddress('http://127.0.0.1:8790');
    expect(explicit.host, '127.0.0.1');
    expect(explicit.port, 8790);
    expect(explicit.tls, isFalse);
  });

  test('the public author is the relay TLS name', () {
    expect(
      authorAddressFor(host: 'lockin.poplabs.dev', port: 443, tls: true),
      'https://lockin.poplabs.dev',
    );
    final target = parseAuthorAddress('https://lockin.poplabs.dev');
    expect(target.host, 'lockin.poplabs.dev');
    expect(target.port, 443);
    expect(target.tls, isTrue);
  });

  test('a local author stays plaintext on 8791', () {
    expect(
      authorAddressFor(host: '127.0.0.1', port: 8790, tls: false),
      '127.0.0.1:8791',
    );
    final target = parseAuthorAddress('127.0.0.1:8791');
    expect(target.host, '127.0.0.1');
    expect(target.port, 8791);
    expect(target.tls, isFalse);
  });
}
