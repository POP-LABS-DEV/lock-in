import 'dart:io' as io;

import 'package:path_provider/path_provider.dart';

import 'client.dart';
import 'device_session.dart';
import 'envelope.dart';

/// A registered device on the relay, enough to mint an author ticket.
///
/// This does not open a partnership, a ledger, or a share attestation.
class AuthorLink {
  AuthorLink({
    required this.client,
    required this.session,
    required this.crypto,
    required this.authorAddress,
  });

  final RelayClient client;
  final DeviceSession session;
  final EnvelopeHelper crypto;
  final String authorAddress;

  Future<List<int>> ticket() => client.issueTicket(session.token);

  Future<void> close() async {
    await client.close();
    await crypto.close();
  }

  /// Dials [addresses], or the same list the buddy session uses.
  ///
  /// [directory] defaults to the buddy support directory so an existing
  /// `relay-device.json` is reused and a second device is not registered.
  static Future<AuthorLink?> open({
    String? directory,
    List<String>? addresses,
    String? authorAddress,
  }) async {
    EnvelopeHelper? crypto;
    RelayClient? client;
    try {
      crypto = await EnvelopeHelper.start();
      final dir = directory ?? await _buddyDirectory();
      await io.Directory(dir).create(recursive: true);
      final key = await crypto.loadDevice(dir);
      for (final address in addresses ?? relayAddresses()) {
        try {
          client = await RelayClient.connect(address);
          final session = await openRelayDevice(
            client: client,
            crypto: crypto,
            key: key,
            directory: dir,
          );
          return AuthorLink(
            client: client,
            session: session,
            crypto: crypto,
            authorAddress: authorAddress ?? client.authorAddress(),
          );
        } catch (_) {
          await client?.close();
          client = null;
        }
      }
      await crypto.close();
      return null;
    } catch (_) {
      await client?.close();
      await crypto?.close();
      return null;
    }
  }
}

Future<String> _buddyDirectory() async {
  final support = await getApplicationSupportDirectory();
  return '${support.path}/buddy';
}
