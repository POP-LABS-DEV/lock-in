import 'package:grpc/grpc.dart';
import 'package:lockin_proto/lockin_proto.dart';

import 'host_platform.dart';
import 'linux/daemon_client.dart';
import 'macos/macos_daemon_client.dart';

/// Desktop `DaemonService` client. Mac talks to `lockind-macos`; Linux talks to `lockind`.
class DesktopDaemonClient {
  DesktopDaemonClient._();

  static final DesktopDaemonClient instance = DesktopDaemonClient._();

  MacDaemonClient get _mac => MacDaemonClient.instance;
  LinuxDaemonClient get _linux => LinuxDaemonClient.instance;

  Future<void> resetConnection() {
    return isMacOSHost ? _mac.resetConnection() : _linux.resetConnection();
  }

  Future<RpcValue> invokeEnforcer(
    String method, [
    List<RpcValue> args = const [],
  ]) {
    return isMacOSHost
        ? _mac.invokeEnforcer(method, args)
        : _linux.invokeEnforcer(method, args);
  }

  Future<RpcValue> invokeDevice(
    String method, [
    List<RpcValue> args = const [],
  ]) {
    return isMacOSHost
        ? _mac.invokeDevice(method, args)
        : _linux.invokeDevice(method, args);
  }

  ResponseStream<WatchEventsResponse> watchEvents({
    EventClientKind kind = EventClientKind.EVENT_CLIENT_KIND_UI,
  }) {
    return isMacOSHost
        ? _mac.watchEvents(kind: kind)
        : _linux.watchEvents(kind: kind);
  }

  Future<SyncStatusEvent> getSyncStatus() {
    return isMacOSHost ? _mac.getSyncStatus() : _linux.getSyncStatus();
  }

  Future<SyncStatusEvent> triggerSync({bool forcePull = false}) {
    return isMacOSHost
        ? _mac.triggerSync(forcePull: forcePull)
        : _linux.triggerSync(forcePull: forcePull);
  }

  Future<StartReversePairResponse> startReversePair({
    String relayAddr = '',
    String displayName = '',
  }) {
    return isMacOSHost
        ? _mac.startReversePair(relayAddr: relayAddr, displayName: displayName)
        : _linux.startReversePair(
            relayAddr: relayAddr,
            displayName: displayName,
          );
  }

  Future<PollReversePairResponse> pollReversePair(String joinId) {
    return isMacOSHost
        ? _mac.pollReversePair(joinId)
        : _linux.pollReversePair(joinId);
  }

  Future<ApproveReversePairResponse> approveReversePair(String qrPayload) {
    return isMacOSHost
        ? _mac.approveReversePair(qrPayload)
        : _linux.approveReversePair(qrPayload);
  }

  Future<JoinWithCodeResponse> joinWithCode({
    required String code,
    String relayAddr = '',
    String displayName = '',
  }) {
    return isMacOSHost
        ? _mac.joinWithCode(
            code: code,
            relayAddr: relayAddr,
            displayName: displayName,
          )
        : _linux.joinWithCode(
            code: code,
            relayAddr: relayAddr,
            displayName: displayName,
          );
  }

  Future<CreatePairCodeResponse> createPairCode() {
    return isMacOSHost ? _mac.createPairCode() : _linux.createPairCode();
  }

  Future<SyncStatusEvent> removeLinkedDevice(String deviceId) {
    return isMacOSHost
        ? _mac.removeLinkedDevice(deviceId)
        : _linux.removeLinkedDevice(deviceId);
  }

  Future<SyncedDeviceApps> getSyncedDeviceApps() {
    return isMacOSHost
        ? _mac.getSyncedDeviceApps()
        : _linux.getSyncedDeviceApps();
  }

  Future<SyncStatusEvent> setDeviceName(
    String displayName, {
    String deviceId = '',
  }) {
    return isMacOSHost
        ? _mac.setDeviceName(displayName, deviceId: deviceId)
        : _linux.setDeviceName(displayName, deviceId: deviceId);
  }

  Future<SyncedAccountProfile> getAccountProfile() {
    return isMacOSHost ? _mac.getAccountProfile() : _linux.getAccountProfile();
  }

  Future<SyncedAccountProfile> setAccountProfile({
    required String displayName,
    List<int>? avatarBytes,
    bool clearAvatar = false,
  }) {
    return isMacOSHost
        ? _mac.setAccountProfile(
            displayName: displayName,
            avatarBytes: avatarBytes,
            clearAvatar: clearAvatar,
          )
        : _linux.setAccountProfile(
            displayName: displayName,
            avatarBytes: avatarBytes,
            clearAvatar: clearAvatar,
          );
  }

  Future<GetAccountRecoveryStatusResponse> getAccountRecoveryStatus() {
    return isMacOSHost
        ? _mac.getAccountRecoveryStatus()
        : _linux.getAccountRecoveryStatus();
  }

  Future<GenerateRecoveryKeyResponse> generateRecoveryKey() {
    return isMacOSHost
        ? _mac.generateRecoveryKey()
        : _linux.generateRecoveryKey();
  }

  Future<ConfirmRecoveryBackupResponse> confirmRecoveryBackup() {
    return isMacOSHost
        ? _mac.confirmRecoveryBackup()
        : _linux.confirmRecoveryBackup();
  }

  Future<SyncStatusEvent> recoverWithKey({
    required String recoveryKey,
    String relayAddr = '',
    String displayName = '',
  }) {
    return isMacOSHost
        ? _mac.recoverWithKey(
            recoveryKey: recoveryKey,
            relayAddr: relayAddr,
            displayName: displayName,
          )
        : _linux.recoverWithKey(
            recoveryKey: recoveryKey,
            relayAddr: relayAddr,
            displayName: displayName,
          );
  }

  Future<List<int>> exportOfflineBackup(String passphrase) {
    return isMacOSHost
        ? _mac.exportOfflineBackup(passphrase)
        : _linux.exportOfflineBackup(passphrase);
  }

  Future<SyncStatusEvent> importOfflineBackup({
    required String passphrase,
    required List<int> archive,
  }) {
    return isMacOSHost
        ? _mac.importOfflineBackup(passphrase: passphrase, archive: archive)
        : _linux.importOfflineBackup(passphrase: passphrase, archive: archive);
  }

  Future<GetTunnelReadinessResponse> getTunnelReadiness() {
    return isMacOSHost
        ? _mac.getTunnelReadiness()
        : _linux.getTunnelReadiness();
  }

  Future<RelayCallResponse> relayCall(RelayCallRequest request) {
    return isMacOSHost ? _mac.relayCall(request) : _linux.relayCall(request);
  }

  ResponseStream<RelayWatchResponse> relayWatch(RelayWatchRequest request) {
    return isMacOSHost ? _mac.relayWatch(request) : _linux.relayWatch(request);
  }
}
