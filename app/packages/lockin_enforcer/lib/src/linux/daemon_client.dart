import 'dart:async';
import 'dart:io' as io;

import 'package:fixnum/fixnum.dart';
import 'package:flutter/services.dart';
import 'package:grpc/grpc.dart';
import 'package:lockin_proto/lockin_proto.dart';

import '../macos/macos_daemon_client.dart';

/// Dart plugin registration entrypoint referenced by `pubspec.yaml` on Linux.
class LockinEnforcerLinux {
  static void registerWith() {
    // Lazily connects to lockind over UDS on first call.
  }
}

/// Singleton Unix-domain-socket gRPC client talking to Linux `lockind` (`DaemonService`).
class LinuxDaemonClient {
  LinuxDaemonClient._();

  static final LinuxDaemonClient instance = LinuxDaemonClient._();

  ClientChannel? _channel;
  DaemonServiceClient? _stub;

  /// Resolves the active daemon socket path (`LOCKIN_SOCKET` -> `/run/lockin/lockind.sock`
  /// -> `$XDG_RUNTIME_DIR/lockin-dev/lockind.sock`).
  static String resolveSocketPath() {
    if (io.Platform.isMacOS) return MacDaemonClient.resolveSocketPath();
    final env = io.Platform.environment['LOCKIN_SOCKET'];
    if (env != null && env.isNotEmpty) return env;
    const prod = '/run/lockin/lockind.sock';
    if (io.FileSystemEntity.typeSync(prod) !=
        io.FileSystemEntityType.notFound) {
      return prod;
    }
    final runtimeDir = io.Platform.environment['XDG_RUNTIME_DIR'];
    if (runtimeDir != null && runtimeDir.isNotEmpty) {
      final dev = '$runtimeDir/lockin-dev/lockind.sock';
      if (io.FileSystemEntity.typeSync(dev) !=
          io.FileSystemEntityType.notFound) {
        return dev;
      }
    }
    return prod;
  }

  DaemonServiceClient _client() {
    final existing = _stub;
    if (existing != null) return existing;
    final path = resolveSocketPath();
    final channel = ClientChannel(
      io.InternetAddress(path, type: io.InternetAddressType.unix),
      port: 0,
      options: const ChannelOptions(
        credentials: ChannelCredentials.insecure(),
        connectTimeout: Duration(seconds: 5),
      ),
    );
    _channel = channel;
    final stub = DaemonServiceClient(channel);
    _stub = stub;
    return stub;
  }

  Future<void> resetConnection() async {
    final ch = _channel;
    _channel = null;
    _stub = null;
    if (ch != null) {
      await ch.shutdown();
    }
  }

  Future<RpcValue> invokeEnforcer(
    String method, [
    List<RpcValue> args = const [],
  ]) async {
    try {
      final resp = await _client().invokeEnforcer(
        InvokeEnforcerRequest(method: method, args: args),
      );
      if (resp.errorCode.isNotEmpty) {
        throw PlatformException(
          code: resp.errorCode,
          message: resp.errorMessage,
        );
      }
      return resp.result;
    } on GrpcError catch (error) {
      throw PlatformException(
        code: 'daemon_unavailable',
        message: error.message ?? 'Could not reach Lock-In Linux daemon.',
      );
    }
  }

  Future<RpcValue> invokeDevice(
    String method, [
    List<RpcValue> args = const [],
  ]) async {
    try {
      final resp = await _client().invokeDevice(
        InvokeDeviceRequest(method: method, args: args),
      );
      if (resp.errorCode.isNotEmpty) {
        throw PlatformException(
          code: resp.errorCode,
          message: resp.errorMessage,
        );
      }
      return resp.result;
    } on GrpcError catch (error) {
      throw PlatformException(
        code: 'daemon_unavailable',
        message: error.message ?? 'Could not reach Lock-In Linux daemon.',
      );
    }
  }

  ResponseStream<WatchEventsResponse> watchEvents({
    EventClientKind kind = EventClientKind.EVENT_CLIENT_KIND_UI,
  }) {
    return _client().watchEvents(WatchEventsRequest(clientKind: kind));
  }

  Future<SyncStatusEvent> getSyncStatus() async {
    final resp = await _client().getSyncStatus(GetSyncStatusRequest());
    return resp.status;
  }

  static const syncDeadline = Duration(seconds: 20);

  Future<SyncStatusEvent> triggerSync({bool forcePull = false}) async {
    try {
      final resp = await _client()
          .triggerSync(TriggerSyncRequest(forcePull: forcePull))
          .timeout(syncDeadline);
      return resp.status;
    } on TimeoutException {
      throw StateError(
        'Sync timed out before rules and live signals finished.',
      );
    }
  }

  Future<StartReversePairResponse> startReversePair({
    String relayAddr = '',
    String displayName = '',
  }) {
    return _client().startReversePair(
      StartReversePairRequest(relayAddr: relayAddr, displayName: displayName),
    );
  }

  Future<PollReversePairResponse> pollReversePair(String joinId) {
    return _client().pollReversePair(PollReversePairRequest(joinId: joinId));
  }

  Future<ApproveReversePairResponse> approveReversePair(String qrPayload) {
    return _client().approveReversePair(
      ApproveReversePairRequest(qrPayload: qrPayload),
    );
  }

  Future<JoinWithCodeResponse> joinWithCode({
    required String code,
    String relayAddr = '',
    String displayName = '',
  }) {
    return _client().joinWithCode(
      JoinWithCodeRequest(
        relayAddr: relayAddr,
        code: code,
        displayName: displayName,
      ),
    );
  }

  Future<CreatePairCodeResponse> createPairCode() {
    return _client().createPairCode(CreatePairCodeRequest());
  }

  Future<SyncStatusEvent> removeLinkedDevice(String deviceId) async {
    final resp = await _client().removeLinkedDevice(
      RemoveLinkedDeviceRequest(deviceId: deviceId),
    );
    return resp.status;
  }

  Future<SyncedDeviceApps> getSyncedDeviceApps() async {
    final resp = await _client().getSyncedDeviceApps(
      GetSyncedDeviceAppsRequest(),
    );
    if (resp.deviceApps.isEmpty) return SyncedDeviceApps();
    return SyncedDeviceApps.fromBuffer(resp.deviceApps);
  }

  Future<SyncStatusEvent> setDeviceName(
    String displayName, {
    String deviceId = '',
  }) async {
    final resp = await _client().setDeviceName(
      SetDeviceNameRequest(displayName: displayName, deviceId: deviceId),
    );
    return resp.status;
  }

  Future<SyncedAccountProfile> getAccountProfile() async {
    final resp = await _client().getAccountProfile(GetAccountProfileRequest());
    if (resp.profile.isEmpty) return SyncedAccountProfile();
    return SyncedAccountProfile.fromBuffer(resp.profile);
  }

  Future<SyncedAccountProfile> setAccountProfile({
    required String displayName,
    List<int>? avatarBytes,
    bool clearAvatar = false,
  }) async {
    final resp = await _client().setAccountProfile(
      SetAccountProfileRequest(
        displayName: displayName,
        avatarBytes: avatarBytes ?? const <int>[],
        updateAvatar: avatarBytes != null,
        clearAvatar: clearAvatar,
      ),
    );
    if (resp.profile.isEmpty) return SyncedAccountProfile();
    return SyncedAccountProfile.fromBuffer(resp.profile);
  }

  Future<GetAccountRecoveryStatusResponse> getAccountRecoveryStatus() {
    return _client().getAccountRecoveryStatus(
      GetAccountRecoveryStatusRequest(),
    );
  }

  Future<GenerateRecoveryKeyResponse> generateRecoveryKey() {
    return _client().generateRecoveryKey(GenerateRecoveryKeyRequest());
  }

  Future<ConfirmRecoveryBackupResponse> confirmRecoveryBackup() {
    return _client().confirmRecoveryBackup(ConfirmRecoveryBackupRequest());
  }

  Future<SyncStatusEvent> recoverWithKey({
    required String recoveryKey,
    String relayAddr = '',
    String displayName = '',
  }) async {
    final resp = await _client().recoverWithKey(
      RecoverWithKeyRequest(
        relayAddr: relayAddr,
        recoveryKey: recoveryKey,
        displayName: displayName,
      ),
    );
    return resp.status;
  }

  Future<List<int>> exportOfflineBackup(String passphrase) async {
    final resp = await _client().exportOfflineBackup(
      ExportOfflineBackupRequest(passphrase: passphrase),
    );
    return resp.archive;
  }

  Future<SyncStatusEvent> importOfflineBackup({
    required String passphrase,
    required List<int> archive,
  }) async {
    final resp = await _client().importOfflineBackup(
      ImportOfflineBackupRequest(passphrase: passphrase, archive: archive),
    );
    return resp.status;
  }

  Future<RequestSourceEditResponse> requestSourceEdit(
    RequestSourceEditRequest request,
  ) {
    return _client().requestSourceEdit(request);
  }

  Future<GetSourceEditLeaseResponse> getSourceEditLease() {
    return _client().getSourceEditLease(GetSourceEditLeaseRequest());
  }

  Future<void> revokeSourceEdit() async {
    await _client().revokeSourceEdit(RevokeSourceEditRequest());
  }

  /// Tunnel plane and handshake. Does not open a WAN socket.
  Future<GetTunnelReadinessResponse> getTunnelReadiness() {
    return _client().getTunnelReadiness(GetTunnelReadinessRequest());
  }

  /// One call to the pinned relay origin. The daemon chooses the host and port.
  Future<RelayCallResponse> relayCall(RelayCallRequest request) {
    return _client().relayCall(request);
  }

  /// `WatchAccount` only. Other paths are rejected by the daemon.
  ResponseStream<RelayWatchResponse> relayWatch(RelayWatchRequest request) {
    return _client().relayWatch(request);
  }
}

// --- RpcValue wire helpers matching crates/lockin-linux/src/ipc/rpc_value.rs ---

RpcValue rpcBool(bool v) => RpcValue(boolValue: v);
RpcValue rpcOptBool(bool? v) =>
    v == null ? RpcValue(nullValue: true) : RpcValue(boolValue: v);
RpcValue rpcInt(int v) => RpcValue(intValue: Int64(v));
RpcValue rpcDouble(double v) => RpcValue(doubleValue: v);
RpcValue rpcString(String v) => RpcValue(stringValue: v);
RpcValue rpcBytes(Uint8List v) => RpcValue(bytesValue: v);
RpcValue rpcStringList(List<String> items) =>
    RpcValue(listValue: RpcList(items: [for (final s in items) rpcString(s)]));
RpcValue rpcList(List<RpcValue> items) =>
    RpcValue(listValue: RpcList(items: items));
RpcValue rpcMap(Map<String, RpcValue> entries) =>
    RpcValue(mapValue: RpcMap(entries: entries.entries));

bool decodeBool(RpcValue v) => v.hasBoolValue() && v.boolValue;
int decodeInt(RpcValue v) => v.hasIntValue() ? v.intValue.toInt() : 0;
String decodeString(RpcValue v) => v.hasStringValue() ? v.stringValue : '';
Uint8List decodeBytes(RpcValue v) =>
    v.hasBytesValue() ? Uint8List.fromList(v.bytesValue) : Uint8List(0);

List<String> decodeStringList(RpcValue v) {
  if (!v.hasListValue()) return const [];
  return [for (final item in v.listValue.items) decodeString(item)];
}

List<Uint8List> decodeBytesList(RpcValue v) {
  if (!v.hasListValue()) return const [];
  return [for (final item in v.listValue.items) decodeBytes(item)];
}

Map<String, RpcValue> decodeMap(RpcValue v) =>
    v.hasMapValue() ? v.mapValue.entries : const {};
