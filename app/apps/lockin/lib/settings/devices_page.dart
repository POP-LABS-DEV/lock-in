import 'dart:async';
import 'dart:io' as io;

import 'package:crypto/crypto.dart';
import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:lockin_enforcer/lockin_enforcer.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

import '../buddy/buddy_provider.dart';
import '../buddy/session.dart';
import '../buddy/wire_session.dart';
import '../data/providers.dart';
import '../device/qr_camera.dart';
import '../enforcer_provider.dart';
import '../relay/client.dart';
import '../relay/device_session.dart';
import '../relay/devices.dart';
import '../relay/sync_notice.dart';
import '../rules/held_edits.dart';
import 'account_dialogs.dart';
import '../rules/edit_outcome.dart';
import 'settings_page.dart';

/// Link phones and computers, sync rules and live facts, and manage linked devices.
class DevicesPage extends ConsumerStatefulWidget {
  const DevicesPage({super.key, this.camera});

  /// Built only while scanning. Goldens and tests leave this null.
  final Widget Function(ValueChanged<String> onCode)? camera;

  @override
  ConsumerState<DevicesPage> createState() => _DevicesPageState();
}

class _DevicesPageState extends ConsumerState<DevicesPage> {
  final _code = TextEditingController();
  final _account = TextEditingController();
  String? _mine;
  String? _fault;
  List<RelayDevice> _devices = const [];
  SyncedAccountProfile _profile = SyncedAccountProfile();
  bool _scanning = false;
  String? _syncStatus;
  String? _factsSummary;
  bool _syncing = false;
  bool _connecting = false;

  @override
  void initState() {
    super.initState();
    WidgetsBinding.instance.addPostFrameCallback((_) {
      final session = ref.read(buddySessionProvider);
      if (session is BuddySession) {
        unawaited(_list(session));
        unawaited(_refreshFacts(session));
      }
    });
  }

  @override
  void dispose() {
    _code.dispose();
    _account.dispose();
    super.dispose();
  }

  Future<void> _refreshFacts(BuddySession session) async {
    try {
      final facts = await session.syncRuntimeFacts();
      if (!mounted) return;
      setState(() => _factsSummary = facts.factsSummary);
    } catch (error) {
      if (!mounted) return;
      setState(() {
        _factsSummary = shownError(
          session.lastFactsError.isEmpty ? error : session.lastFactsError,
        );
      });
    }
  }

  void _onScannedCode(String raw) {
    final enroll = EnrollPayload.tryParse(raw);
    if (enroll != null) {
      setState(() => _scanning = false);
      final session = ref.read(buddySessionProvider);
      if (session is BuddySession) {
        unawaited(_confirmReverseQr(session, enroll));
      }
      return;
    }
    final parsed = PairingPayload.tryParse(raw);
    if (parsed != null) {
      _code.text = parsed.code;
      _account.text = parsed.accountId;
      setState(() => _scanning = false);
      return;
    }
    final digits = raw.replaceAll(RegExp(r'[^0-9]'), '');
    if (digits.length == 6) {
      _code.text = digits;
      setState(() => _scanning = false);
    }
  }

  Future<void> _reconnectRelay() async {
    if (_connecting) return;
    setState(() {
      _connecting = true;
      _fault = null;
    });
    final enforcer = ref.read(enforcerProvider);
    final deviceRepo = ref.read(deviceRepoProvider);
    final networkRepo = ref.read(networkRepoProvider);
    final opened = await BuddySession.open(
      enforcer: enforcer,
      readInstalledApps: deviceRepo.installedApps,
      readDeviceState: deviceRepo.state,
      readNetworkRuntime: networkRepo.runtime,
    );
    if (!mounted) return;
    if (opened == null) {
      setState(() {
        _connecting = false;
        _fault =
            'Could not reach relay (${BuddySession.lastAddress ?? publicRelayAddress}). Check the network.';
      });
      return;
    }
    wireLiveBuddySession(ref, opened);
    setState(() {
      _connecting = false;
      _fault = null;
    });
    await _list(opened);
    await _refreshFacts(opened);
  }

  @override
  Widget build(BuildContext context) {
    if (isLinuxDesktop || isMacOSHost) return const _ComputerDevicesPage();
    final session = ref.watch(buddySessionProvider);
    if (session is! BuddySession) {
      return LockinScaffold(
        title: 'Other Devices',
        onBack: () => settingsBack(context),
        body: LockinList(
          children: [
            LockinCard(
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  const Text('This phone is not connected to the relay yet.'),
                  const SizedBox(height: LockinSpace.md),
                  if (_fault != null && _fault!.isNotEmpty) ...[
                    NoticeBanner(message: _fault!, tone: NoticeTone.warning),
                    const SizedBox(height: LockinSpace.md),
                  ],
                  LockinButton(
                    label: _connecting ? 'Connecting…' : 'Reconnect to relay',
                    icon: Icons.sync_rounded,
                    onPressed: _connecting
                        ? null
                        : () => unawaited(_reconnectRelay()),
                  ),
                ],
              ),
            ),
          ],
        ),
      );
    }
    final accountId = session.phone.session.accountId;
    final thisId = session.phone.session.deviceId;
    final summary = session.lastFactsError.isNotEmpty
        ? session.lastFactsError
        : (_factsSummary?.isNotEmpty == true
              ? _factsSummary
              : (session.lastFactsSummary.isNotEmpty
                    ? session.lastFactsSummary
                    : null));
    return DevicesScreen(
      onBack: () => settingsBack(context),
      accountId: accountId,
      devices: [
        for (final device in _devices)
          LinkedDevice(
            deviceId: device.deviceId,
            thisPhone: device.deviceId == thisId,
            displayName: syncedDeviceLabel(
              deviceId: device.deviceId,
              profile: _profile,
              relayName: device.displayName,
            ),
            computer: device.platform == Platform.PLATFORM_LINUX,
          ),
      ],
      linkCode: _mine,
      qrPayload: _mine == null
          ? null
          : PairingPayload(
              accountId: accountId,
              code: _mine!,
              host: session.phone.client.host,
            ).toUriString(),
      scanning: _scanning,
      scanner: _scanning
          ? (widget.camera?.call(_onScannedCode) ?? qrCamera(_onScannedCode))
          : null,
      codeController: _code,
      syncStatus: _syncStatus,
      factsSummary: summary,
      syncing: _syncing,
      fault: _fault,
      onSync: () => _syncToServer(session),
      onRestore: () => _restoreFromServer(session),
      onShowCode: () => _show(session),
      onToggleScan: () => setState(() => _scanning = !_scanning),
      onJoin: () => _join(session),
      onRefresh: () => _list(session),
      onRemove: (id) => _remove(session, id),
      onRename: (id) => unawaited(_rename(session, id)),
    );
  }

  Future<void> _show(BuddySession session) async {
    setState(() => _fault = null);
    try {
      final code = await session.phone.client.createLinkCode(
        session.phone.session.token,
      );
      if (mounted) setState(() => _mine = code);
    } catch (_) {
      if (mounted) setState(() => _fault = 'Could not generate a link code.');
    }
  }

  Future<void> _join(BuddySession session) async {
    var code = _code.text.trim();
    var accountId = _account.text.trim();

    final fromCode = PairingPayload.tryParse(code);
    if (fromCode != null) {
      code = fromCode.code;
      accountId = fromCode.accountId;
      _code.text = code;
      _account.text = accountId;
    } else {
      final fromAccount = PairingPayload.tryParse(accountId);
      if (fromAccount != null) {
        code = fromAccount.code;
        accountId = fromAccount.accountId;
        _code.text = code;
        _account.text = accountId;
      }
    }

    code = code.replaceAll(RegExp(r'[^0-9]'), '');
    if (code.isEmpty) {
      setState(() => _fault = 'Enter the six-digit link code.');
      return;
    }
    try {
      await DeviceLink.join(
        client: session.phone.client,
        crypto: session.crypto,
        code: code,
        accountId: accountId,
      );
      if (mounted) setState(() => _fault = null);
      await _list(session);
    } catch (_) {
      if (mounted) setState(() => _fault = 'That code did not join.');
    }
  }

  bool _sameRelayTarget(RelayClient client, String offeredHost) {
    final raw = offeredHost.trim();
    if (raw.isEmpty) return false;
    final target = parseRelayAddress(raw);
    return target.host.toLowerCase() == client.host.toLowerCase() &&
        target.port == client.port &&
        target.tls == client.tls;
  }

  String _enrollFingerprint(EnrollPayload payload) {
    try {
      final ed = decodeEnrollKey(payload.ed25519B64);
      return sha256.convert(ed).toString();
    } catch (_) {
      return payload.ed25519B64;
    }
  }

  Future<void> _confirmReverseQr(
    BuddySession session,
    EnrollPayload payload,
  ) async {
    if (!_sameRelayTarget(session.phone.client, payload.host)) {
      if (mounted) {
        setState(
          () => _fault = 'That computer is offering a different relay host than this phone.',
        );
      }
      return;
    }
    final name = payload.displayName.isEmpty ? 'Computer' : payload.displayName;
    final fingerprint = _enrollFingerprint(payload);
    final confirmed = await showDialog<bool>(
      context: context,
      builder: (context) => AlertDialog(
        title: const Text('Link this computer?'),
        content: Text(
          'Lock-In will transfer the account key to $name.\n\n'
          'Relay: ${payload.host}\n'
          'Key fingerprint: $fingerprint',
        ),
        actions: [
          TextButton(
            onPressed: () => Navigator.of(context).pop(false),
            child: const Text('Cancel'),
          ),
          FilledButton(
            onPressed: () => Navigator.of(context).pop(true),
            child: const Text('Link computer'),
          ),
        ],
      ),
    );
    if (confirmed != true || !mounted) return;
    await _approveComputer(session, payload);
  }

  /// Enrolls a computer from its pair QR after the user confirms the host and key.
  Future<void> _approveComputer(
    BuddySession session,
    EnrollPayload payload,
  ) async {
    setState(() {
      _fault = null;
      _syncStatus = 'Linking computer…';
    });
    try {
      final link =
          session.deviceLink ??
          DeviceLink(
            client: session.phone.client,
            crypto: session.crypto,
            session: session.phone.session,
            accountKey: await DeviceLink.loadOrCreateAccountKey(
              session.directory,
              session.crypto,
            ),
            directory: session.directory,
          );
      final approved = await link.approveReverseQr(payload);
      if (mounted) {
        final name = approved.device.displayName.isEmpty
            ? 'Computer'
            : approved.device.displayName;
        setState(
          () => _syncStatus = 'Linked $name. Syncing rules & live facts…',
        );
      }
      await _list(session);
      unawaited(_syncToServer(session));
    } catch (_) {
      if (mounted) {
        setState(() => _fault = 'That computer could not be linked.');
      }
    }
  }

  Future<void> _list(BuddySession session) async {
    try {
      final rows = await session.phone.client.listDevices(
        session.phone.session.token,
      );
      final profile = await _loadNames(session);
      if (mounted) {
        setState(() {
          _devices = rows;
          _profile = profile;
        });
      }
    } catch (_) {
      if (mounted) setState(() => _fault = 'Could not load linked devices.');
    }
  }

  Future<SyncedAccountProfile> _loadNames(BuddySession session) async {
    final link = session.deviceLink;
    if (link == null) return SyncedAccountProfile();
    try {
      final synced = await link.syncAccountProfile(
        selfDeviceName: session.displayName,
      );
      final adopted = (synced.profile.deviceNames[session.phone.deviceId] ?? '')
          .trim();
      if (adopted.isNotEmpty) {
        session.displayName = adopted;
        session.phone.ledger.deviceName = adopted;
      }
      return synced.profile;
    } catch (_) {
      return link.loadCachedAccountProfile();
    }
  }

  Future<void> _rename(BuddySession session, String deviceId) async {
    final current = syncedDeviceLabel(
      deviceId: deviceId,
      profile: _profile,
      relayName:
          _devices
              .where((device) => device.deviceId == deviceId)
              .map((device) => device.displayName)
              .firstOrNull ??
          '',
    );
    final next = await promptAccountText(
      context,
      title: 'Device Name',
      subtitle: 'Encrypted on the relay. Your other devices and buddies show this name.',
      hint: 'e.g. Pixel or Arch Desktop',
      initialValue: current,
    );
    if (next == null || !mounted) return;
    try {
      await session.renameLinkedDevice(deviceId, next);
      if (mounted) setState(() => _fault = null);
      await _list(session);
    } catch (_) {
      if (mounted) setState(() => _fault = 'Could not rename that device.');
    }
  }

  Future<void> _remove(BuddySession session, String deviceId) async {
    try {
      await session.phone.client.removeDevice(
        token: session.phone.session.token,
        deviceId: deviceId,
      );
      await _list(session);
    } catch (_) {
      if (mounted) setState(() => _fault = 'Could not remove that device.');
    }
  }

  Future<void> _syncToServer(BuddySession session) async {
    final link = session.deviceLink;
    if (link == null) {
      setState(() => _syncStatus = 'Relay not connected.');
      return;
    }
    setState(() {
      _syncing = true;
      _fault = null;
    });
    try {
      final repo = ref.read(policyRepoProvider);
      final bundleBytes = await repo.readBundle();
      final bundle = bundleBytes.isEmpty
          ? PolicyBundle()
          : PolicyBundle.fromBuffer(bundleBytes);
      final synced = await link.syncPolicyBundle(bundle);
      if (synced.changedLocally) {
        await repo.restoreBundle(synced.bundle.writeToBuffer());
      }
      final facts = await session.syncRuntimeFacts();
      final waiting = await _waitingSentence();
      if (mounted) {
        setState(() {
          _syncStatus = waiting.isNotEmpty
              ? syncWaitingNotice(waiting)
              : 'Synced version ${synced.version} to server (${synced.bundle.flows.length} rules).';
          if (facts.factsSummary.isNotEmpty) {
            _factsSummary = facts.factsSummary;
          }
          _syncing = false;
        });
      }
    } catch (error) {
      final waiting = await _waitingSentence();
      if (mounted) {
        setState(() {
          _syncStatus = syncFailureNotice(error, waiting: waiting);
          _syncing = false;
        });
      }
    }
  }

  Future<String> _waitingSentence() async {
    try {
      final bytes = await ref.read(policyRepoProvider).readPendingEdits();
      return heldEditSentences(bytes);
    } catch (_) {
      return '';
    }
  }

  Future<void> _restoreFromServer(BuddySession session) async {
    final link = session.deviceLink;
    if (link == null) {
      setState(() => _syncStatus = 'Relay not connected.');
      return;
    }
    setState(() {
      _syncing = true;
      _fault = null;
    });
    try {
      final remote = await link.getPolicy();
      final repo = ref.read(policyRepoProvider);
      final result = await repo.restoreBundle(remote.bundle.writeToBuffer());
      if (!mounted) return;
      if (result.challengeId != null) {
        final done = await openHeldEdit(context, result);
        if (!mounted) return;
        setState(() {
          _syncing = false;
          _syncStatus = done
              ? 'Restored version ${remote.version} (${remote.bundle.flows.length} rules, ${remote.bundle.profiles.length} profiles).'
              : 'Unlock to finish restoring rules from the server.';
        });
        return;
      }
      setState(() {
        if (result.ok) {
          _syncStatus =
              'Restored version ${remote.version} (${remote.bundle.flows.length} rules, ${remote.bundle.profiles.length} profiles).';
        } else {
          final reason = result.reason?.trim();
          _syncStatus = (reason == null || reason.isEmpty)
              ? 'Restore failed.'
              : 'Restore failed: ${shownError(reason)}';
        }
        _syncing = false;
      });
    } catch (error) {
      if (mounted) {
        setState(() {
          final text = error.toString();
          if (text.contains('not found') ||
              text.contains('StatusCode.notFound')) {
            _syncStatus = 'No backup found on server for this account.';
          } else {
            _syncStatus = 'Restore failed: ${shownError(error)}';
          }
          _syncing = false;
        });
      }
    }
  }
}

/// Devices screen on a computer. The daemon owns the relay session, the
/// encryption key, and the sync engine; this page only drives it.
class _ComputerDevicesPage extends StatefulWidget {
  const _ComputerDevicesPage();

  @override
  State<_ComputerDevicesPage> createState() => _ComputerDevicesPageState();
}

class _ComputerDevicesPageState extends State<_ComputerDevicesPage> {
  final _code = TextEditingController();
  SyncStatusEvent? _status;
  SyncedAccountProfile _profile = SyncedAccountProfile();
  String? _pairQr;
  String? _pairNote;
  String? _linkCode;
  String? _linkQr;
  String? _fault;
  String? _syncNote;
  bool _syncing = false;
  Timer? _poll;

  DesktopDaemonClient get _daemon => DesktopDaemonClient.instance;

  String get _name {
    final saved = _status?.displayName.trim() ?? '';
    return saved.isNotEmpty ? saved : io.Platform.localHostname;
  }

  @override
  void initState() {
    super.initState();
    unawaited(_refresh());
  }

  @override
  void dispose() {
    _poll?.cancel();
    _code.dispose();
    super.dispose();
  }

  Future<void> _refresh() async {
    try {
      final status = await _daemon.getSyncStatus();
      SyncedAccountProfile profile = SyncedAccountProfile();
      try {
        profile = await _daemon.getAccountProfile();
      } catch (_) {}
      if (mounted) {
        setState(() {
          _status = status;
          _profile = profile;
          if (status.lastError.isNotEmpty) {
            _fault = shownError(status.lastError);
          } else if (status.connected) {
            _syncNote =
                'Synced with ${status.linkedDeviceCount > 0 ? status.linkedDeviceCount : status.devices.length} linked devices.';
          }
        });
      }
    } catch (_) {
      if (mounted) {
        setState(() => _fault = 'The Lock-In daemon is not running.');
      }
    }
  }

  Future<void> _showPairQr() async {
    _poll?.cancel();
    setState(() {
      _fault = null;
      _linkCode = null;
      _linkQr = null;
    });
    try {
      final started = await _daemon.startReversePair(displayName: _name);
      if (!mounted) return;
      setState(() {
        _pairQr = started.qrPayload;
        _pairNote = 'Open Other Devices on your phone and scan this code.';
      });
      _poll = Timer.periodic(
        const Duration(seconds: 2),
        (_) => unawaited(_checkPair(started.joinId)),
      );
    } catch (error) {
      if (mounted) {
        setState(
          () => _fault = 'Could not create pair QR: ${shownError(error)}',
        );
      }
    }
  }

  Future<void> _showLinkCode() async {
    _poll?.cancel();
    setState(() {
      _fault = null;
      _pairQr = null;
      _pairNote = null;
    });
    try {
      final created = await _daemon.createPairCode();
      if (!mounted) return;
      final accountId = _status?.accountId ?? '';
      setState(() {
        _linkCode = created.code;
        _linkQr = PairingPayload(
          accountId: accountId,
          code: created.code,
          host: '',
        ).toUriString();
      });
    } catch (error) {
      if (mounted) {
        setState(
          () => _fault = 'Could not generate a link code: ${shownError(error)}',
        );
      }
    }
  }

  Future<void> _removeDevice(String deviceId) async {
    if (_syncing) return;
    setState(() {
      _syncing = true;
      _fault = null;
    });
    try {
      final updated = await _daemon.removeLinkedDevice(deviceId);
      if (!mounted) return;
      setState(() {
        _status = updated;
        _syncing = false;
        _syncNote =
            'Synced with ${updated.linkedDeviceCount > 0 ? updated.linkedDeviceCount : updated.devices.length} linked devices.';
      });
    } catch (error) {
      if (mounted) {
        setState(() {
          _syncing = false;
          _fault = 'Could not remove that device: ${shownError(error)}';
        });
      }
    }
  }

  Future<void> _checkPair(String joinId) async {
    try {
      final poll = await _daemon.pollReversePair(joinId);
      if (!mounted) return;
      if (poll.expired) {
        _poll?.cancel();
        setState(() {
          _pairQr = null;
          _pairNote = 'That code expired. Show a new one.';
        });
      } else if (poll.approved) {
        _poll?.cancel();
        setState(() {
          _pairQr = null;
          _pairNote = null;
          _syncNote = 'Linked. Syncing rules & live facts…';
        });
        await _sync();
      }
    } catch (_) {
      // Keep polling until the code expires.
    }
  }

  Future<void> _join() async {
    final code = _code.text.replaceAll(RegExp(r'[^0-9]'), '');
    if (code.length != 6) {
      setState(() => _fault = 'Enter the six-digit link code.');
      return;
    }
    setState(() => _fault = null);
    try {
      await _daemon.joinWithCode(code: code, displayName: _name);
      if (!mounted) return;
      _code.clear();
      await _sync();
    } catch (error) {
      if (mounted) {
        setState(() => _fault = 'Could not join: ${shownError(error)}');
      }
    }
  }

  Future<void> _sync({bool pull = false}) async {
    setState(() {
      _syncing = true;
      _fault = null;
    });
    try {
      final status = await _daemon.triggerSync(forcePull: pull);
      if (!mounted) return;
      setState(() {
        _status = status;
        _syncing = false;
        _syncNote = status.lastError.isNotEmpty
            ? syncFailureNotice(status.lastError)
            : 'Synced with ${status.linkedDeviceCount} linked devices.';
      });
    } catch (error) {
      if (mounted) {
        setState(() {
          _syncing = false;
          _syncNote = syncFailureNotice(error);
        });
      }
    }
  }

  Future<void> _rename(String deviceId) async {
    final listed = _status?.devices ?? const <SyncLinkedDevice>[];
    var relayName = '';
    for (final device in listed) {
      if (device.deviceId == deviceId) {
        relayName = device.displayName;
        break;
      }
    }
    if (relayName.isEmpty && deviceId == (_status?.deviceId ?? '')) {
      relayName = _name;
    }
    final current = syncedDeviceLabel(
      deviceId: deviceId,
      profile: _profile,
      relayName: relayName,
    );
    if (!mounted) return;
    final next = await promptAccountText(
      context,
      title: 'Device Name',
      subtitle: 'Encrypted on the relay. Your other devices and buddies show this name.',
      hint: 'e.g. Pixel or Arch Desktop',
      initialValue: current,
    );
    if (next == null || !mounted) return;
    try {
      await _daemon.setDeviceName(next, deviceId: deviceId);
      if (!mounted) return;
      setState(() => _fault = null);
      await _refresh();
    } catch (_) {
      if (mounted) setState(() => _fault = 'Could not rename that device.');
    }
  }

  @override
  Widget build(BuildContext context) {
    final status = _status;
    final deviceId = status?.deviceId ?? '';
    final listed = status?.devices ?? const <SyncLinkedDevice>[];
    final linkedDevices = listed.isNotEmpty
        ? [
            for (final d in listed)
              LinkedDevice(
                deviceId: d.deviceId,
                thisPhone: d.deviceId == deviceId,
                displayName: syncedDeviceLabel(
                  deviceId: d.deviceId,
                  profile: _profile,
                  relayName: d.displayName.isNotEmpty
                      ? d.displayName
                      : (d.deviceId == deviceId ? _name : ''),
                ),
                computer: d.platform == Platform.PLATFORM_LINUX,
              ),
          ]
        : [
            if (deviceId.isNotEmpty)
              LinkedDevice(
                deviceId: deviceId,
                thisPhone: true,
                displayName: _name,
                computer: true,
              ),
          ];
    final factsSummary = status?.syncedFactsSummary ?? '';
    final connected = status?.connected ?? false;
    return DevicesScreen(
      onBack: () => settingsBack(context),
      thisComputer: true,
      accountId: status?.accountId ?? '',
      devices: linkedDevices,
      linkCode: _linkCode,
      qrPayload: _linkQr,
      pairQrPayload: _pairQr,
      pairQrNote: _pairNote,
      onShowPairQr: _showPairQr,
      onShowCode: connected ? () => unawaited(_showLinkCode()) : null,
      onRemove: connected ? (id) => unawaited(_removeDevice(id)) : null,
      onRename: deviceId.isEmpty ? null : (id) => unawaited(_rename(id)),
      codeController: _code,
      syncStatus: _syncNote,
      factsSummary: factsSummary.isEmpty ? null : factsSummary,
      syncing: _syncing,
      fault: _fault,
      onSync: () => unawaited(_sync()),
      onRestore: () => unawaited(_sync(pull: true)),
      onJoin: () => unawaited(_join()),
      onRefresh: () => unawaited(_sync()),
    );
  }
}
