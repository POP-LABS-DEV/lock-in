import 'dart:convert';
import 'dart:io' as io;

import 'package:fixnum/fixnum.dart';
import 'package:grpc/grpc.dart';
// ignore: implementation_imports
import 'package:grpc/src/client/channel.dart'
    as grpc_channel
    show ClientChannel;

import 'package:lockin_enforcer/lockin_enforcer.dart'
    show isLinuxDesktop, isMacOSHost;

import '../platform/capabilities.dart';

import 'package:lockin_proto/lockin_proto.dart';

import 'daemon_relay_connector.dart';
import 'envelope.dart';
import 'happy_eyeballs.dart';

/// grpc.dart exports only the concrete [ClientChannel]. A SOCKS channel is a
/// ClientTransportConnectorChannel, so a relay channel is their shared base.
typedef RelayChannel = grpc_channel.ClientChannel;

class DeviceSession {
  DeviceSession({
    required this.keyId,
    required this.ed25519,
    required this.x25519,
    required this.deviceId,
    required this.accountId,
    required this.token,
  });

  final String keyId;
  final List<int> ed25519;
  final List<int> x25519;
  final String deviceId;
  final String accountId;
  String token;
}

class RelayClient {
  RelayClient._(
    this._process,
    this._channel,
    this.stateDir,
    this.port,
    this.host, {
    this.tls = false,
  });

  RelayClient.local({
    required io.Process process,
    required RelayChannel channel,
    required io.Directory stateDir,
    required int port,
    String host = '127.0.0.1',
  }) : this._(process, channel, stateDir, port, host);

  final io.Process? _process;
  final RelayChannel _channel;
  final io.Directory? stateDir;
  final int port;
  final String host;
  final bool tls;

  late final DeviceServiceClient devices = DeviceServiceClient(_channel);
  late final PairingServiceClient pairing = PairingServiceClient(_channel);
  late final SyncServiceClient sync = SyncServiceClient(_channel);
  late final CatalogServiceClient catalog = CatalogServiceClient(_channel);
  late final RelayServiceClient relay = RelayServiceClient(_channel);
  late final ShareServiceClient shares = ShareServiceClient(_channel);
  late final EmergencyServiceClient emergency = EmergencyServiceClient(
    _channel,
  );

  String get relayPubkeyFile {
    final dir = stateDir;
    if (dir == null) throw StateError('remote relay');
    return '${dir.path}/relay.ed25519.pub';
  }

  static Future<RelayClient> connect(String address) async {
    final target = parseRelayAddress(address);
    final client = RelayClient._(
      null,
      relayChannel(target.host, target.port, tls: target.tls),
      null,
      target.port,
      target.host,
      tls: target.tls,
    );
    await client.relay.health(
      HealthRequest(),
      options: CallOptions(timeout: Duration(seconds: target.tls ? 10 : 3)),
    );
    return client;
  }

  Future<DeviceSession> register(EnvelopeHelper crypto) async {
    final key = await crypto.keygen();
    final response = await devices.registerDevice(
      RegisterDeviceRequest(
        platform: PlatformCapabilities.relayPlatform,
        ed25519PublicKey: key.ed25519,
        x25519PublicKey: key.x25519,
      ),
    );
    return DeviceSession(
      keyId: key.id,
      ed25519: key.ed25519,
      x25519: key.x25519,
      deviceId: response.deviceId,
      accountId: response.accountId,
      token: response.sessionToken,
    );
  }

  Future<String> createLinkCode(String token) async {
    final response = await devices.createLinkCode(
      CreateLinkCodeRequest(),
      options: bearer(token),
    );
    return response.code;
  }

  Future<LinkDeviceResponse> linkDevice({
    required String code,
    required List<int> ed25519,
    required List<int> x25519,
    required List<int> keyProof,
  }) {
    return devices.linkDevice(
      LinkDeviceRequest(
        code: code,
        platform: PlatformCapabilities.relayPlatform,
        ed25519PublicKey: ed25519,
        x25519PublicKey: x25519,
        keyProof: keyProof,
      ),
    );
  }

  Future<CreateJoinRequestResponse> createJoinRequest({
    required List<int> ed25519,
    required List<int> x25519,
    required List<int> keyProof,
    String displayName = '',
  }) {
    return devices.createJoinRequest(
      CreateJoinRequestRequest(
        platform: PlatformCapabilities.relayPlatform,
        ed25519PublicKey: ed25519,
        x25519PublicKey: x25519,
        displayName: displayName,
        keyProof: keyProof,
      ),
    );
  }

  /// Enrolls a computer that showed a Reverse-QR and hands it the account key.
  Future<RelayDevice> approveJoinRequest({
    required String token,
    required String joinId,
    required List<int> expectedEd25519,
    required SealedEnvelope keyTransfer,
  }) async {
    final response = await devices.approveJoinRequest(
      ApproveJoinRequestRequest(
        joinId: joinId,
        expectedEd25519PublicKey: expectedEd25519,
        keyTransfer: keyTransfer,
      ),
      options: bearer(token),
    );
    return response.device;
  }

  Future<GetChallengeResponse> getChallenge(String deviceId) {
    return devices.getChallenge(
      GetChallengeRequest(deviceId: deviceId),
      options: CallOptions(timeout: const Duration(seconds: 5)),
    );
  }

  Future<RefreshSessionResponse> refresh({
    required String deviceId,
    required List<int> proof,
    String displayName = '',
  }) {
    return devices.refreshSession(
      RefreshSessionRequest(
        deviceId: deviceId,
        proof: proof,
        displayName: displayName,
      ),
      options: CallOptions(timeout: const Duration(seconds: 5)),
    );
  }

  Future<List<RelayPartnership>> listPartnerships(String token) async {
    final response = await pairing.listPartnerships(
      ListPartnershipsRequest(),
      options: bearer(token),
    );
    return response.partnerships;
  }

  Future<List<RelayDevice>> listDevices(String token) async {
    final response = await devices.listDevices(
      ListDevicesRequest(),
      options: bearer(token),
    );
    return response.devices;
  }

  Future<List<int>> issueTicket(String token) async {
    final response = await devices.issueAuthorTicket(
      IssueAuthorTicketRequest(),
      options: bearer(token),
    );
    return response.ticket;
  }

  Future<String> partner({
    required DeviceSession inviter,
    required DeviceSession acceptor,
    required EnvelopeHelper crypto,
  }) async {
    final inviteSignature = await crypto.sign(inviter.keyId, inviter.ed25519);
    final created = await pairing.createInvite(
      CreateInviteRequest(
        ed25519PublicKey: inviter.ed25519,
        x25519PublicKey: inviter.x25519,
        signature: inviteSignature,
      ),
      options: bearer(inviter.token),
    );
    final looked = await pairing.getInvite(
      GetInviteRequest(code: created.code),
    );
    final acceptSignature = await crypto.sign(acceptor.keyId, acceptor.ed25519);
    final accepted = await pairing.acceptInvite(
      AcceptInviteRequest(
        token: looked.token,
        ed25519PublicKey: acceptor.ed25519,
        x25519PublicKey: acceptor.x25519,
        signature: acceptSignature,
      ),
      options: bearer(acceptor.token),
    );
    final id = accepted.partnership.partnershipId;
    if (id.isEmpty) throw StateError('no partnership');
    return id;
  }

  Future<void> putBlob({
    required String token,
    required String partnershipId,
    required SealedEnvelope envelope,
  }) async {
    final response = await sync.putBlob(
      PutBlobRequest(partnershipId: partnershipId, envelope: envelope),
      options: bearer(token),
    );
    if (response.blobId.trim().isEmpty) {
      throw StateError('relay did not return a blob id');
    }
  }

  Future<List<StoredBlob>> listBlobs({
    required String token,
    required String partnershipId,
    int sinceUnixMs = 0,
  }) async {
    final response = await sync.listBlobs(
      ListBlobsRequest(
        partnershipId: partnershipId,
        sinceUnixMs: Int64(sinceUnixMs),
      ),
      options: bearer(token),
    );
    return response.blobs;
  }

  /// The author rides the relay's TLS name. A plaintext relay keeps port 8791.
  /// `LOCKIN_AUTHOR_ADDR` overrides either one.
  String authorAddress() {
    final chosen = io.Platform.environment['LOCKIN_AUTHOR_ADDR'];
    if (chosen != null && chosen.isNotEmpty) return chosen;
    return authorAddressFor(host: host, port: port, tls: tls);
  }

  Future<void> removeDevice({required String token, required String deviceId}) {
    return devices.removeDevice(
      RemoveDeviceRequest(deviceId: deviceId),
      options: bearer(token),
    );
  }

  /// Field-sealed by the relay. Call this only with a token the phone actually has.
  Future<void> setPushToken({required String token, required String session}) {
    return devices.setPushToken(
      SetPushTokenRequest(token: token),
      options: bearer(session),
    );
  }

  Future<int> putSelfBlob({
    required String token,
    required SealedEnvelope envelope,
    required int expectedVersion,
  }) async {
    final response = await sync.putSelfBlob(
      PutSelfBlobRequest(
        envelope: envelope,
        expectedVersion: Int64(expectedVersion),
      ),
      options: bearer(token),
    );
    return response.version.toInt();
  }

  Future<GetSelfBlobResponse> getSelfBlob(String token) {
    return sync.getSelfBlob(GetSelfBlobRequest(), options: bearer(token));
  }

  Future<int> putStateBlob({
    required String token,
    required String namespace,
    required SealedEnvelope envelope,
    required int expectedVersion,
  }) async {
    final response = await sync.putStateBlob(
      PutStateBlobRequest(
        namespace: namespace,
        envelope: envelope,
        expectedVersion: Int64(expectedVersion),
      ),
      options: bearer(token),
    );
    return response.version.toInt();
  }

  Future<GetStateBlobResponse> getStateBlob(String token, String namespace) {
    return sync.getStateBlob(
      GetStateBlobRequest(namespace: namespace),
      options: bearer(token),
    );
  }

  /// Live notices when another device on this account writes. The stream ends
  /// when the relay or the network drops it; the caller reconnects.
  ResponseStream<WatchAccountResponse> watchAccount(String token) {
    return sync.watchAccount(
      WatchAccountRequest(),
      options: bearer(token, timeout: null),
    );
  }

  Future<void> putKeyTransfer({
    required String token,
    required String toDeviceId,
    required SealedEnvelope envelope,
  }) {
    return devices.putKeyTransfer(
      PutKeyTransferRequest(toDeviceId: toDeviceId, envelope: envelope),
      options: bearer(token),
    );
  }

  Future<GetKeyTransferResponse> getKeyTransfer(String token) {
    return devices.getKeyTransfer(
      GetKeyTransferRequest(),
      options: bearer(token),
    );
  }

  Future<RelayDevice> renameDevice({
    required String token,
    required String displayName,
  }) async {
    final response = await devices.renameDevice(
      RenameDeviceRequest(displayName: displayName),
      options: bearer(token),
    );
    return response.device;
  }

  Future<int> setRecoveryKey({
    required String token,
    required List<int> recoveryEd25519PublicKey,
    required List<int> wrappedAccountBlob,
  }) async {
    final response = await devices.setRecoveryKey(
      SetRecoveryKeyRequest(
        recoveryEd25519PublicKey: recoveryEd25519PublicKey,
        wrappedAccountBlob: wrappedAccountBlob,
      ),
      options: bearer(token),
    );
    return response.updatedAtUnixMs.toInt();
  }

  Future<GetRecoveryStatusResponse> getRecoveryStatus(String token) {
    return devices.getRecoveryStatus(
      GetRecoveryStatusRequest(),
      options: bearer(token),
    );
  }

  Future<GetRecoveryChallengeResponse> getRecoveryChallenge(
    List<int> recoveryEd25519PublicKey,
  ) {
    return devices.getRecoveryChallenge(
      GetRecoveryChallengeRequest(
        recoveryEd25519PublicKey: recoveryEd25519PublicKey,
      ),
    );
  }

  Future<RecoverAccountResponse> recoverAccount({
    required List<int> recoveryEd25519PublicKey,
    required List<int> proof,
    required Platform platform,
    required List<int> ed25519PublicKey,
    required List<int> x25519PublicKey,
    required String displayName,
    required List<int> deviceProof,
  }) {
    return devices.recoverAccount(
      RecoverAccountRequest(
        recoveryEd25519PublicKey: recoveryEd25519PublicKey,
        proof: proof,
        platform: platform,
        ed25519PublicKey: ed25519PublicKey,
        x25519PublicKey: x25519PublicKey,
        displayName: displayName,
        deviceProof: deviceProof,
      ),
    );
  }

  Future<List<int>> extensionCatalog(String token) async {
    final response = await catalog.getExtensionCapabilities(
      GetExtensionCapabilitiesRequest(),
      options: bearer(token),
    );
    return response.catalog;
  }

  CallOptions bearer(
    String token, {
    Duration? timeout = const Duration(seconds: 5),
  }) {
    return CallOptions(
      metadata: {'authorization': 'Bearer $token'},
      timeout: timeout,
    );
  }

  Future<void> close() async {
    final process = _process;
    // A local relay stays up until this process is killed. Waiting for it to
    // finish the connection first never returns.
    if (process != null) {
      await _channel.terminate();
      process.kill();
      await process.exitCode;
    } else {
      await _channel.shutdown();
    }
    final dir = stateDir;
    if (dir != null && dir.existsSync()) {
      await dir.delete(recursive: true);
    }
  }
}

/// Domain-separated labels the device key signs for relay auth proofs.
const relaySessionChallengeLabel = 'lockin-session-challenge-v1';
const relayRecoveryChallengeLabel = 'lockin-recovery-challenge-v1';
const relayRecoverDeviceLabel = 'lockin-recover-device-v1';
const relayLinkDeviceLabel = 'lockin-link-device-v1';
const relayJoinCreateLabel = 'lockin-join-create-v1';

/// Domain-separated bytes the device key signs for relay auth proofs.
List<int> relayProofMessage(String label, List<List<int>> parts) {
  return <int>[...utf8.encode(label), 0, for (final part in parts) ...part];
}

/// Proof bytes for [RelayClient.createJoinRequest].
List<int> joinCreateProofMessage(List<int> ed25519, List<int> x25519) {
  return relayProofMessage(relayJoinCreateLabel, [ed25519, x25519]);
}

void requireChallengeNonce(List<int> nonce) {
  if (nonce.length != 32) {
    throw StateError('Relay challenge nonce must be 32 bytes.');
  }
}

class RelayTarget {
  const RelayTarget(this.host, this.port, this.tls);

  final String host;
  final int port;
  final bool tls;
}

/// `https://host` is TLS on 443. `host:port` and `http://` stay plaintext.
RelayTarget parseRelayAddress(String address) {
  final trimmed = address.trim();
  if (trimmed.isEmpty) throw StateError('relay address');
  final withScheme = trimmed.contains('://') ? trimmed : 'http://$trimmed';
  final uri = Uri.parse(withScheme);
  if (uri.host.isEmpty || (uri.scheme != 'http' && uri.scheme != 'https')) {
    throw StateError('relay address');
  }
  final tls = uri.scheme == 'https';
  final port = uri.hasPort ? uri.port : (tls ? 443 : 8790);
  return RelayTarget(uri.host, port, tls);
}

/// `https://host` is the public author on 443. `host:port` stays plaintext on 8791.
String authorAddressFor({
  required String host,
  required int port,
  required bool tls,
}) {
  if (!tls) return '$host:8791';
  if (port == 443) return 'https://$host';
  return 'https://$host:$port';
}

RelayTarget parseAuthorAddress(String address) {
  final trimmed = address.trim();
  if (trimmed.isEmpty) throw StateError('author address');
  final withScheme = trimmed.contains('://') ? trimmed : 'http://$trimmed';
  final uri = Uri.parse(withScheme);
  if (uri.host.isEmpty || (uri.scheme != 'http' && uri.scheme != 'https')) {
    throw StateError('author address');
  }
  final tls = uri.scheme == 'https';
  final port = uri.hasPort ? uri.port : (tls ? 443 : 8791);
  return RelayTarget(uri.host, port, tls);
}

/// Public author on port 443 uses the same desktop daemon pipe as the relay.
RelayChannel authorChannel(
  String address, {
  bool? linuxDesktop,
  bool? macDesktop,
  DaemonRelayTransport? transport,
}) {
  final target = parseAuthorAddress(address);
  return relayChannel(
    target.host,
    target.port,
    tls: target.tls,
    linuxDesktop: linuxDesktop,
    macDesktop: macDesktop,
    transport: transport,
  );
}

ClientChannel grpcChannel(
  int port, {
  String host = '127.0.0.1',
  bool tls = false,
}) {
  return ClientChannel(
    host,
    port: port,
    options: ChannelOptions(
      credentials: tls
          ? ChannelCredentials.secure()
          : const ChannelCredentials.insecure(),
      connectTimeout: Duration(seconds: tls ? 10 : 3),
    ),
  );
}

/// Direct dial. `https://lockin.poplabs.dev` uses the system trust store.
///
/// Retired: Android sent 100.x relay addresses through TailSocks.
/// if (!io.Platform.isAndroid || pinned != null || !host.startsWith('100.')) {
///   return grpcChannel(port, host: host);
/// }
/// return ClientTransportConnectorChannel(
///   Socks5TransportConnector(
///     targetHost: host,
///     targetPort: port,
///     timeout: const Duration(seconds: 3),
///   ),
///   options: const ChannelOptions(
///     credentials: ChannelCredentials.insecure(),
///     connectTimeout: Duration(seconds: 3),
///   ),
/// );
/// Desktop production calls to lockin.poplabs.dev:443 go through the local daemon.
///
/// A hostname that is not that daemon pipe is dialed with Happy Eyeballs.
/// IPv4 is looked up on its own and started immediately. The IPv6 lookup is
/// capped, and the race includes TLS. The handshake names HTTP/2, which the
/// account server requires. A hanging IPv6 path cannot use the 5 second sync
/// call. IP literals stay on [grpcChannel]. A daemon failure fails the call.
/// This does not open a WAN socket instead of the daemon pipe.
bool relayUsesDaemon({
  required String host,
  required int port,
  required bool linuxDesktop,
  bool macDesktop = false,
}) {
  return (linuxDesktop || macDesktop) &&
      host.toLowerCase() == 'lockin.poplabs.dev' &&
      port == 443;
}

RelayChannel relayChannel(
  String host,
  int port, {
  bool tls = false,
  bool? linuxDesktop,
  bool? macDesktop,
  DaemonRelayTransport? transport,
}) {
  final linux = linuxDesktop ?? isLinuxDesktop;
  final mac = macDesktop ?? isMacOSHost;
  if (relayUsesDaemon(
    host: host,
    port: port,
    linuxDesktop: linux,
    macDesktop: mac,
  )) {
    return ClientTransportConnectorChannel(
      DaemonRelayConnector(transport: transport),
      options: const ChannelOptions(
        credentials: ChannelCredentials.insecure(),
        connectTimeout: Duration(seconds: 10),
      ),
    );
  }
  if (io.InternetAddress.tryParse(host) == null) {
    final timeout = Duration(seconds: tls ? 10 : 3);
    return ClientTransportConnectorChannel(
      HappyEyeballsConnector(
        host: host,
        port: port,
        tls: tls,
        connectTimeout: timeout,
      ),
      options: ChannelOptions(
        credentials: tls
            ? ChannelCredentials.secure(authority: host)
            : ChannelCredentials.insecure(authority: host),
        connectTimeout: timeout,
      ),
    );
  }
  return grpcChannel(port, host: host, tls: tls);
}
