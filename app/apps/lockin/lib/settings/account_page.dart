import 'dart:async';
import 'dart:convert';
import 'dart:io' as io;
import 'dart:typed_data';

import 'package:file_picker/file_picker.dart';
import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:lockin_enforcer/lockin_enforcer.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';
import 'package:path_provider/path_provider.dart';

import '../buddy/buddy_channel.dart';
import '../buddy/buddy_provider.dart';
import '../buddy/session.dart';
import '../buddy/wire_session.dart';
import '../data/providers.dart';
import '../device/facts.dart';
import '../device/protection_facts.dart';
import '../enforcer_provider.dart';
import '../platform/capabilities.dart';
import '../relay/avatar_image.dart';
import '../relay/client.dart';
import '../relay/device_session.dart';
import '../relay/devices.dart';
import '../relay/envelope.dart';
import 'account_dialogs.dart';
import 'account_provider.dart';
import 'settings_page.dart';

/// Persisted relay enrollment read before a live [BuddySession] attaches.
class SavedAccountEnrollment {
  const SavedAccountEnrollment({
    required this.deviceId,
    this.accountId = '',
    this.customDisplayName = '',
  });

  final String deviceId;
  final String accountId;
  final String customDisplayName;
}

/// Fetches Linux sync status for [AccountPage]. Overridable in tests.
final accountLinuxSyncStatusProvider =
    Provider<Future<SyncStatusEvent> Function()>(
      (_) => DesktopDaemonClient.instance.getSyncStatus,
    );

/// Fetches Linux account profile for [AccountPage]. Overridable in tests.
final accountLinuxProfileProvider =
    Provider<Future<SyncedAccountProfile> Function()>(
      (_) => DesktopDaemonClient.instance.getAccountProfile,
    );

/// Fetches Linux recovery status for [AccountPage]. Overridable in tests.
final accountLinuxRecoveryProvider =
    Provider<Future<GetAccountRecoveryStatusResponse> Function()>(
      (_) => DesktopDaemonClient.instance.getAccountRecoveryStatus,
    );

/// Reads the persisted Android relay enrollment so Account shows this device's
/// ID on cold start before a live [BuddySession] connects.
final accountSavedEnrollmentProvider =
    Provider<Future<SavedAccountEnrollment?> Function()>(
      (_) => _readSavedAccountEnrollment,
    );

Future<SavedAccountEnrollment?> _readSavedAccountEnrollment() async {
  try {
    final support = await getApplicationSupportDirectory();
    final file = io.File('${support.path}/buddy/relay-device.json');
    if (!file.existsSync()) return null;
    final decoded = jsonDecode(await file.readAsString());
    if (decoded is! Map) return null;
    final deviceId = decoded['deviceId'];
    if (deviceId is! String || deviceId.isEmpty) return null;
    final accountId = decoded['accountId'];
    final customName = decoded['customDisplayName'];
    return SavedAccountEnrollment(
      deviceId: deviceId,
      accountId: accountId is String ? accountId : '',
      customDisplayName: customName is String ? customName.trim() : '',
    );
  } catch (_) {
    return null;
  }
}

class AccountPage extends ConsumerStatefulWidget {
  const AccountPage({super.key});

  @override
  ConsumerState<AccountPage> createState() => _AccountPageState();
}

class _AccountPageState extends ConsumerState<AccountPage> {
  SyncedAccountProfile _profile = SyncedAccountProfile();
  SyncStatusEvent? _linuxStatus;
  bool _linuxStatusLoaded = false;
  SavedAccountEnrollment? _savedEnrollment;
  String _deviceName = '';
  bool _recoveryConfigured = false;
  int _recoveryBackedUpAt = 0;
  bool _protectionActive = false;
  bool _busy = false;
  String? _statusMessage;
  String? _fault;

  bool get _isLinux => PlatformCapabilities.isDesktop;

  @override
  void initState() {
    super.initState();
    unawaited(_load());
  }

  Future<void> _load() async {
    var locked = _protectionActive;
    try {
      final commitmentBytes = await ref.read(commitmentRepoProvider).read();
      final commitment = decodeCommitment(commitmentBytes);
      locked = protectionOn(commitment);
    } catch (_) {
      // Keep loading account identity and device ID even if commitment fails.
    }

    try {
      if (_isLinux) {
        SyncStatusEvent? status;
        try {
          status = await ref.read(accountLinuxSyncStatusProvider)();
          if (mounted) {
            final fallbackName = status.displayName.trim().isNotEmpty
                ? status.displayName.trim()
                : io.Platform.localHostname;
            setState(() {
              _linuxStatus = status;
              _linuxStatusLoaded = true;
              _protectionActive = locked;
              if (_deviceName.isEmpty) _deviceName = fallbackName;
            });
          }
        } catch (error) {
          if (mounted) {
            setState(() {
              _linuxStatusLoaded = true;
              _protectionActive = locked;
              _fault = 'Could not load account details: ${shownError(error)}';
            });
          }
          return;
        }
        var profile = SyncedAccountProfile();
        try {
          profile = await ref.read(accountLinuxProfileProvider)();
        } catch (_) {}
        var configured = false;
        var backedUp = profile.recoveryBackedUpAtUnixMs.toInt();
        try {
          final rec = await ref.read(accountLinuxRecoveryProvider)();
          configured = rec.configured;
          if (rec.backedUpAtUnixMs.toInt() > backedUp) {
            backedUp = rec.backedUpAtUnixMs.toInt();
          }
        } catch (_) {}
        final fromProfile = status.deviceId.isEmpty
            ? ''
            : (profile.deviceNames[status.deviceId] ?? '').trim();
        final devName = fromProfile.isNotEmpty
            ? fromProfile
            : (status.displayName.trim().isNotEmpty
                  ? status.displayName.trim()
                  : io.Platform.localHostname);
        if (!mounted) return;
        setState(() {
          _linuxStatus = status;
          _linuxStatusLoaded = true;
          _profile = profile;
          _deviceName = devName;
          _recoveryConfigured = configured;
          _recoveryBackedUpAt = backedUp;
          _protectionActive = locked;
          _fault = null;
        });
        ref
            .read(accountIdentityProvider.notifier)
            .applyProfile(profile, deviceName: devName);
        return;
      }

      final session = ref.read(buddySessionProvider);
      if (session is BuddySession) {
        final profile = await session.cachedProfile();
        var configured = false;
        var backedUp = profile.recoveryBackedUpAtUnixMs.toInt();
        final link = session.deviceLink;
        if (link != null) {
          try {
            final rec = await link.getRecoveryStatus();
            configured = rec.configured;
            if (rec.backedUpAtUnixMs > backedUp) {
              backedUp = rec.backedUpAtUnixMs;
            }
          } catch (_) {}
        }
        final fromProfile = session.phone.session.deviceId.isEmpty
            ? ''
            : (profile.deviceNames[session.phone.session.deviceId] ?? '')
                  .trim();
        if (fromProfile.isNotEmpty) {
          session.displayName = fromProfile;
          session.phone.ledger.deviceName = fromProfile;
        }
        final devName = fromProfile.isNotEmpty
            ? fromProfile
            : (session.displayName.trim().isNotEmpty
                  ? session.displayName.trim()
                  : 'This phone');
        if (!mounted) return;
        setState(() {
          _savedEnrollment = null;
          _profile = profile;
          _deviceName = devName;
          _recoveryConfigured = configured;
          _recoveryBackedUpAt = backedUp;
          _protectionActive = locked;
          _fault = null;
        });
        ref
            .read(accountIdentityProvider.notifier)
            .applyProfile(profile, deviceName: devName);
      } else {
        final saved = await ref.read(accountSavedEnrollmentProvider)();
        if (!mounted) return;
        setState(() {
          _savedEnrollment = saved;
          _protectionActive = locked;
          _deviceName = (saved != null && saved.customDisplayName.isNotEmpty)
              ? saved.customDisplayName
              : 'This phone';
        });
      }
    } catch (error) {
      if (!mounted) return;
      setState(
        () => _fault = 'Could not load account details: ${shownError(error)}',
      );
    }
  }

  Future<void> _editProfileName() async {
    final next = await promptAccountText(
      context,
      title: 'Profile Name',
      subtitle:
          'Auto-shared end-to-end encrypted with your buddies and devices.',
      hint: 'Your name (e.g. Alex)',
      initialValue: _profile.displayName,
    );
    if (next == null || !mounted) return;
    await _runBusy(() async {
      SyncedAccountProfile saved;
      if (_isLinux) {
        saved = await DesktopDaemonClient.instance.setAccountProfile(
          displayName: next,
        );
      } else {
        final session = ref.read(buddySessionProvider);
        if (session is! BuddySession) {
          throw StateError('Connect to the relay first.');
        }
        saved = await session.updateProfile(profileName: next);
      }
      if (!mounted) return;
      setState(() {
        _profile = saved;
        _statusMessage = 'Profile name updated and shared.';
      });
      ref
          .read(accountIdentityProvider.notifier)
          .applyProfile(saved, deviceName: _deviceName);
    });
  }

  Future<void> _pickAvatar() async {
    final picked = await FilePicker.pickFiles(type: FileType.image);
    if (picked.isEmpty || !mounted) return;
    final raw = await picked.first.readAsBytes();
    if (raw.isEmpty || !mounted) return;
    await _runBusy(() async {
      final processed = await avatarForSync(raw);
      SyncedAccountProfile saved;
      if (_isLinux) {
        saved = await DesktopDaemonClient.instance.setAccountProfile(
          displayName: _profile.displayName,
          avatarBytes: processed.bytes,
        );
      } else {
        final session = ref.read(buddySessionProvider);
        if (session is! BuddySession) {
          throw StateError('Connect to the relay first.');
        }
        saved = await session.updateProfile(
          profileName: _profile.displayName,
          avatarBytes: processed.bytes,
        );
      }
      if (!mounted) return;
      setState(() {
        _profile = saved;
        _statusMessage = 'Profile photo updated and shared.';
      });
      ref
          .read(accountIdentityProvider.notifier)
          .applyProfile(saved, deviceName: _deviceName);
    });
  }

  Future<void> _removeAvatar() async {
    await _runBusy(() async {
      SyncedAccountProfile saved;
      if (_isLinux) {
        saved = await DesktopDaemonClient.instance.setAccountProfile(
          displayName: _profile.displayName,
          clearAvatar: true,
        );
      } else {
        final session = ref.read(buddySessionProvider);
        if (session is! BuddySession) {
          throw StateError('Connect to the relay first.');
        }
        saved = await session.updateProfile(
          profileName: _profile.displayName,
          clearAvatar: true,
        );
      }
      if (!mounted) return;
      setState(() {
        _profile = saved;
        _statusMessage = 'Profile photo removed.';
      });
      ref
          .read(accountIdentityProvider.notifier)
          .applyProfile(saved, deviceName: _deviceName);
    });
  }

  Future<void> _editDeviceName() async {
    final next = await promptAccountText(
      context,
      title: 'Device Name',
      subtitle: 'Encrypted on the relay. Your other devices and buddies show this name.',
      hint: PlatformCapabilities.isMacOS
          ? 'e.g. MacBook'
          : (_isLinux ? 'e.g. Arch Desktop' : 'e.g. Pixel 11 Pro'),
      initialValue: _deviceName,
    );
    if (next == null || !mounted) return;
    await _runBusy(() async {
      if (_isLinux) {
        final updated = await DesktopDaemonClient.instance.setDeviceName(next);
        if (!mounted) return;
        setState(() {
          _linuxStatus = updated;
          _deviceName = next;
          _statusMessage = 'Device renamed to $next.';
        });
      } else {
        final session = ref.read(buddySessionProvider);
        if (session is! BuddySession) {
          throw StateError('Connect to the relay first.');
        }
        final saved = await session.renameDevice(next);
        if (!mounted) return;
        setState(() {
          _deviceName = saved;
          _statusMessage = 'Device renamed to $saved.';
        });
      }
      ref.read(accountIdentityProvider.notifier).setDeviceName(next);
    });
  }

  Future<void> _openRecoveryKeyFlow() async {
    await _runBusy(() async {
      String generatedKey;
      if (_isLinux) {
        final resp = await DesktopDaemonClient.instance.generateRecoveryKey();
        generatedKey = resp.recoveryKey;
      } else {
        final session = ref.read(buddySessionProvider);
        final link = session is BuddySession ? session.deviceLink : null;
        if (link == null) throw StateError('Connect to the relay first.');
        final resp = await link.generateAndRegisterRecoveryKey();
        generatedKey = resp.recoveryKey;
      }
      if (!mounted) return;
      setState(() => _recoveryConfigured = true);
      await _showRecoverySheet(generatedKey);
    });
  }

  Future<void> _showRecoverySheet(String initialKey) async {
    var activeKey = initialKey;
    var saved = false;
    var sheetBusy = false;
    String? sheetFault;
    await showModalBottomSheet<void>(
      context: context,
      isScrollControlled: true,
      backgroundColor: Colors.transparent,
      builder: (sheetContext) {
        return StatefulBuilder(
          builder: (context, setSheetState) {
            return RecoveryKeySheet(
              recoveryKey: activeKey,
              alreadySaved: saved,
              busy: sheetBusy,
              fault: sheetFault,
              onConfirmSaved: saved
                  ? null
                  : () async {
                      setSheetState(() {
                        sheetBusy = true;
                        sheetFault = null;
                      });
                      try {
                        int at;
                        if (_isLinux) {
                          final res = await DesktopDaemonClient.instance
                              .confirmRecoveryBackup();
                          at = res.backedUpAtUnixMs.toInt();
                        } else {
                          final session = ref.read(buddySessionProvider);
                          final link = session is BuddySession
                              ? session.deviceLink
                              : null;
                          if (link == null) {
                            throw StateError('Relay not connected.');
                          }
                          at = await link.confirmRecoveryBackup();
                        }
                        if (mounted) {
                          setState(() {
                            _recoveryBackedUpAt = at;
                            _statusMessage = 'Recovery Key marked as saved.';
                          });
                        }
                        if (sheetContext.mounted) {
                          setSheetState(() {
                            saved = true;
                            sheetBusy = false;
                          });
                          Navigator.of(sheetContext).pop();
                        }
                      } catch (err) {
                        if (sheetContext.mounted) {
                          setSheetState(() {
                            sheetBusy = false;
                            sheetFault = '$err';
                          });
                        }
                      }
                    },
              onRotate: () async {
                setSheetState(() {
                  sheetBusy = true;
                  sheetFault = null;
                });
                try {
                  String nextKey;
                  if (_isLinux) {
                    final resp = await DesktopDaemonClient.instance
                        .generateRecoveryKey();
                    nextKey = resp.recoveryKey;
                  } else {
                    final session = ref.read(buddySessionProvider);
                    final link = session is BuddySession
                        ? session.deviceLink
                        : null;
                    if (link == null) throw StateError('Relay not connected.');
                    final resp = await link.generateAndRegisterRecoveryKey();
                    nextKey = resp.recoveryKey;
                  }
                  if (sheetContext.mounted) {
                    setSheetState(() {
                      activeKey = nextKey;
                      saved = false;
                      sheetBusy = false;
                    });
                  }
                } catch (err) {
                  if (sheetContext.mounted) {
                    setSheetState(() {
                      sheetBusy = false;
                      sheetFault = '$err';
                    });
                  }
                }
              },
              onClose: () => Navigator.of(sheetContext).pop(),
            );
          },
        );
      },
    );
  }

  Future<void> _restoreWithKey() async {
    if (_protectionActive) return;
    final rawKey = await promptRecoveryKeyInput(context);
    if (rawKey == null || !mounted) return;
    await _runBusy(() async {
      if (_isLinux) {
        final status = await DesktopDaemonClient.instance.recoverWithKey(
          recoveryKey: rawKey,
          displayName: _deviceName,
        );
        if (!mounted) return;
        setState(() {
          _linuxStatus = status;
          _statusMessage = 'Account restored and synced from relay.';
        });
        await _load();
        return;
      }
      final enforcer = ref.read(enforcerProvider);
      final deviceRepo = ref.read(deviceRepoProvider);
      final support = await getApplicationSupportDirectory();
      final dir = '${support.path}/buddy';
      final crypto = await EnvelopeHelper.start();
      RelayClient? client;
      try {
        for (final addr in relayAddresses()) {
          try {
            client = await RelayClient.connect(addr);
            break;
          } catch (_) {}
        }
        if (client == null) {
          throw StateError('Could not reach relay.');
        }
        final recovered = await recoverAccountWithKey(
          client: client,
          crypto: crypto,
          directory: dir,
          recoveryKey: rawKey,
          displayName: _deviceName,
        );
        final link = DeviceLink(
          client: client,
          crypto: crypto,
          session: recovered.session,
          accountKey: recovered.accountKey,
          directory: dir,
        );
        try {
          final remotePolicy = await link.getPolicy();
          await ref
              .read(policyRepoProvider)
              .restoreBundle(remotePolicy.bundle.writeToBuffer());
        } catch (_) {}
        try {
          await link.syncAccountProfile(selfDeviceName: _deviceName);
        } catch (_) {}
      } finally {
        await client?.close();
        await crypto.close();
      }
      final networkRepo = ref.read(networkRepoProvider);
      final reopened = await BuddySession.open(
        enforcer: enforcer,
        readInstalledApps: deviceRepo.installedApps,
        readDeviceState: deviceRepo.state,
        readNetworkRuntime: networkRepo.runtime,
      );
      if (reopened != null) {
        wireLiveBuddySession(ref, reopened);
        await reopened.syncRuntimeFacts();
      }
      if (!mounted) return;
      setState(
        () => _statusMessage = 'Account restored and synced from relay.',
      );
      await _load();
    });
  }

  Future<void> _exportBackup() async {
    final passphrase = await promptBackupPassphrase(
      context,
      title: 'Export Encrypted Backup',
      subtitle: 'Choose a passphrase to lock your .lockinbackup file (Argon2id + XChaCha20-Poly1305).',
      confirm: true,
      submitLabel: 'Export',
    );
    if (passphrase == null || !mounted) return;
    await _runBusy(() async {
      List<int> archiveBytes;
      if (_isLinux) {
        archiveBytes = await DesktopDaemonClient.instance.exportOfflineBackup(
          passphrase,
        );
      } else {
        final session = ref.read(buddySessionProvider);
        final link = session is BuddySession ? session.deviceLink : null;
        if (link == null) throw StateError('Connect to the relay first.');
        final bundle = await ref.read(policyRepoProvider).readBundle();
        archiveBytes = await link.exportOfflineBackup(
          passphrase: passphrase,
          policyBundleBytes: bundle,
          sourceDeviceName: _deviceName,
        );
      }
      final bytes = Uint8List.fromList(archiveBytes);
      final savedUri = await FilePicker.saveFile(
        dialogTitle: 'Save Encrypted Lock-In Backup',
        fileName: 'lockin-backup.lockinbackup',
        bytes: bytes,
      );
      if (savedUri != null && _isLinux && savedUri.isScheme('file')) {
        await io.File.fromUri(savedUri).writeAsBytes(bytes, flush: true);
      }
      if (!mounted) return;
      if (savedUri != null) {
        setState(() => _statusMessage = 'Encrypted backup saved.');
      }
    });
  }

  Future<void> _importBackup() async {
    if (_protectionActive) return;
    final picked = await FilePicker.pickFiles(type: FileType.any);
    if (picked.isEmpty || !mounted) return;
    final raw = await picked.first.readAsBytes();
    if (raw.isEmpty || !mounted) return;
    final passphrase = await promptBackupPassphrase(
      context,
      title: 'Import Encrypted Backup',
      subtitle: 'Enter the passphrase used when exporting this backup file.',
      confirm: false,
      submitLabel: 'Import',
    );
    if (passphrase == null || !mounted) return;
    await _runBusy(() async {
      if (_isLinux) {
        final status = await DesktopDaemonClient.instance.importOfflineBackup(
          passphrase: passphrase,
          archive: raw,
        );
        if (!mounted) return;
        setState(() {
          _linuxStatus = status;
          _statusMessage = 'Encrypted backup imported.';
        });
        await _load();
        return;
      }
      final session = ref.read(buddySessionProvider);
      final link = session is BuddySession ? session.deviceLink : null;
      if (link == null) throw StateError('Connect to the relay first.');
      final archive = await link.importOfflineBackup(
        passphrase: passphrase,
        archiveBytes: raw,
      );
      if (archive.policyBundle.isNotEmpty) {
        await ref
            .read(policyRepoProvider)
            .restoreBundle(Uint8List.fromList(archive.policyBundle));
      }
      if (!mounted) return;
      setState(() => _statusMessage = 'Encrypted backup imported.');
      await _load();
    });
  }

  Future<void> _runBusy(Future<void> Function() action) async {
    if (_busy) return;
    setState(() {
      _busy = true;
      _fault = null;
      _statusMessage = null;
    });
    try {
      await action();
    } catch (error) {
      if (mounted) setState(() => _fault = shownError(error));
    } finally {
      if (mounted) setState(() => _busy = false);
    }
  }

  @override
  Widget build(BuildContext context) {
    final avatar = _profile.avatarBytes.isEmpty
        ? null
        : Uint8List.fromList(_profile.avatarBytes);
    if (_isLinux) {
      final status = _linuxStatus;
      final host = _deviceName.isNotEmpty
          ? _deviceName
          : (io.Platform.localHostname.isEmpty
                ? 'This computer'
                : io.Platform.localHostname);
      final initial = host.substring(0, 1).toUpperCase();
      final connected = status?.connected ?? false;
      final linked = status?.linkedDeviceCount ?? 0;
      return AccountScreen(
        onBack: () => settingsBack(context),
        thisComputer: true,
        profileName: _profile.displayName,
        avatarBytes: avatar,
        accountId: status?.accountId ?? '',
        deviceInitial: initial,
        deviceName: host,
        deviceStatus: (status != null && status.deviceId.isNotEmpty)
            ? status.deviceId
            : (_linuxStatusLoaded ? 'Not paired yet' : 'Loading…'),
        relayTitle: status == null
            ? 'Root daemon'
            : (connected ? 'Relay connected' : 'Relay offline'),
        relayDetail: status == null
            ? 'Waiting for the Lock-In daemon to report relay status.'
            : (status.relayAddr.isNotEmpty
                  ? '${status.relayAddr} · $linked linked device${linked == 1 ? '' : 's'}'
                  : 'Pair with your phone in Other Devices to sync rules.'),
        relayBadge: status == null ? null : (connected ? 'Synced' : 'Offline'),
        linkedDevicesLabel: linked > 0
            ? '$linked linked device${linked == 1 ? '' : 's'}'
            : 'Pair and sync linked devices',
        recoveryConfigured: _recoveryConfigured,
        recoverySaved: _recoveryConfigured && _recoveryBackedUpAt > 0,
        protectionOn: _protectionActive,
        busy: _busy,
        statusMessage: _statusMessage,
        fault: _fault,
        note: (status != null && status.lastError.isNotEmpty)
            ? 'Last sync error: ${shownError(status.lastError)}'
            : 'End-to-end encrypted sync runs inside lockind.',
        onEditProfileName: _editProfileName,
        onPickAvatar: _pickAvatar,
        onRemoveAvatar: _removeAvatar,
        onEditDeviceName: _editDeviceName,
        onRecoveryKey: _openRecoveryKeyFlow,
        onRestoreWithKey: _restoreWithKey,
        onExportBackup: _exportBackup,
        onImportBackup: _importBackup,
        onOpenDevices: () => context.push('/settings/devices'),
      );
    }

    ref.listen<BuddyChannel?>(buddySessionProvider, (previous, next) {
      if (previous != next) unawaited(_load());
    });
    final session = ref.watch(buddySessionProvider);
    final phone = session is BuddySession ? session.phone : null;
    final saved = _savedEnrollment;
    final devName = _deviceName.isNotEmpty
        ? _deviceName
        : ((saved != null && saved.customDisplayName.isNotEmpty)
              ? saved.customDisplayName
              : 'This phone');
    final initial = devName.substring(0, 1).toUpperCase();
    final connected = session is BuddySession && phone != null;
    final linked = session is BuddySession ? session.linkedDeviceCount : 0;
    final sharesAllowed = session?.sharesAllowed ?? false;
    final accountId = connected
        ? phone.session.accountId
        : (saved?.accountId ?? '');
    final deviceStatus = !connected
        ? ((saved != null && saved.deviceId.isNotEmpty)
              ? saved.deviceId
              : 'Not registered with the relay')
        : (phone.session.deviceId.isEmpty
              ? 'Registered, no device id yet'
              : phone.session.deviceId);
    return AccountScreen(
      onBack: () => settingsBack(context),
      profileName: _profile.displayName,
      avatarBytes: avatar,
      accountId: accountId,
      deviceInitial: initial,
      deviceName: devName,
      deviceStatus: deviceStatus,
      relayTitle: !connected
          ? 'No relay session'
          : (sharesAllowed ? 'Pinned relay' : 'Relay connected'),
      relayDetail: !connected
          ? 'Connect to the relay to sync rules, profile, and recovery keys.'
          : (sharesAllowed
                ? 'This relay matched a pinned measurement.'
                : 'End-to-end encrypted relay sync is active.'),
      relayBadge: !connected ? null : (sharesAllowed ? 'Pinned' : 'Connected'),
      linkedDevicesLabel: linked > 0
          ? '$linked linked device${linked == 1 ? '' : 's'}'
          : 'Pair and sync linked devices',
      recoveryConfigured: _recoveryConfigured,
      recoverySaved: _recoveryConfigured && _recoveryBackedUpAt > 0,
      protectionOn: _protectionActive,
      busy: _busy,
      statusMessage: _statusMessage,
      fault: _fault,
      note: !connected
          ? 'Key shares stay on this phone until a relay is attested.'
          : (sharesAllowed
                ? 'Key shares can be sent to this relay.'
                : 'Key shares stay on this phone.'),
      onEditProfileName: connected ? _editProfileName : null,
      onPickAvatar: connected ? _pickAvatar : null,
      onRemoveAvatar: connected ? _removeAvatar : null,
      onEditDeviceName: connected ? _editDeviceName : null,
      onRecoveryKey: connected ? _openRecoveryKeyFlow : null,
      onRestoreWithKey: _restoreWithKey,
      onExportBackup: connected ? _exportBackup : null,
      onImportBackup: connected ? _importBackup : null,
      onOpenDevices: () => context.push('/settings/devices'),
    );
  }
}
