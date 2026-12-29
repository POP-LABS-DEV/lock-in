import 'dart:async';

import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

import '../buddy/buddy_provider.dart';
import '../data/edit_result.dart';
import '../data/lockin_log.dart';
import '../data/providers.dart';
import '../platform/capabilities.dart';
import '../settings/clock.dart';
import '../settings/settings_page.dart';
import 'facts.dart';
import 'linux_device_api.dart';
import 'protection_facts.dart';
import 'remembered_setup.dart';
import 'way_form.dart';
import 'way_form_view.dart';

class ProtectPage extends ConsumerStatefulWidget {
  const ProtectPage({
    super.key,
    this.onDone,
    this.onBack,
    this.onSkip,
    this.title = 'Turn On Protection',
  });

  /// Runs after protection turns on. Defaults to going back.
  final VoidCallback? onDone;
  final VoidCallback? onBack;

  /// Shows a Not now button when set.
  final VoidCallback? onSkip;
  final String title;

  @override
  ConsumerState<ProtectPage> createState() => _ProtectPageState();
}

class _ProtectPageState extends ConsumerState<ProtectPage> {
  final _ways = <WayForm>[WayForm('way-1')];
  var _next = 2;
  var _delayId = '60';
  var _busy = false;
  var _later = false;
  DateTime? _activateAt;
  String? _fault;
  DeviceState? _device;
  Commitment? _commitment;

  @override
  void initState() {
    super.initState();
    for (final way in _ways) {
      way.listen(_changed);
    }
    unawaited(_load());
  }

  @override
  void dispose() {
    for (final way in _ways) {
      way.dispose();
    }
    super.dispose();
  }

  void _changed() => setState(() {});

  /// Fills the form from the last setup. Does not turn protection on.
  void _showRemembered(RememberedSetup setup) {
    for (final way in _ways) {
      way.dispose();
    }
    _ways
      ..clear()
      ..addAll(setup.ways);
    _next = setup.nextWayNumber;
    _delayId = setup.delayId;
    for (final way in _ways) {
      way.listen(_changed);
    }
  }

  Future<void> _load() async {
    try {
      final deviceBytes = await ref.read(deviceRepoProvider).state();
      final commitmentBytes = await ref.read(commitmentRepoProvider).read();
      if (!mounted) return;
      final commitment = decodeCommitment(commitmentBytes);
      final setup = rememberedSetup(commitment);
      setState(() {
        _device = decodeDevice(deviceBytes);
        _commitment = commitment;
        if (setup != null) _showRemembered(setup);
      });
    } catch (_) {
      if (!mounted) return;
      setState(
        () => _fault = 'Could not read ${PlatformCapabilities.deviceNoun}.',
      );
    }
  }

  void _addWay() {
    final way = WayForm('way-$_next');
    _next += 1;
    way.listen(_changed);
    setState(() => _ways.add(way));
  }

  void _remove(WayForm way) {
    if (_ways.length < 2) return;
    setState(() => _ways.remove(way));
    way.dispose();
  }

  List<WayForm> _live(bool linked) =>
      _ways.where((way) => way.nonempty(linked)).toList();

  Future<void> _turnOn(bool linked) async {
    setState(() {
      _busy = true;
      _fault = null;
    });
    final delay = int.parse(_delayId);
    final live = _live(linked);
    final repo = ref.read(commitmentRepoProvider);
    final now = ref.read(settingsClockProvider)();
    if (_later) {
      final at = _activateAt ?? defaultActivation(now);
      final timeFault = activationTimeFault(at, now);
      if (timeFault != null) {
        setState(() {
          _busy = false;
          _fault = timeFault;
        });
        return;
      }
      final result = await repo.scheduleProtection(
        protectionWaysPlan(ways: live, delayMinutes: delay, linked: linked),
        at.millisecondsSinceEpoch,
        now,
      );
      if (!mounted) return;
      await _finish(result);
      return;
    }
    final result = live.length >= 2 || live.any((way) => way.biometric)
        ? await repo.turnOnWays(
            protectionWaysPlan(ways: live, delayMinutes: delay, linked: linked),
            now,
          )
        : await _turnOnOne(
            live.isEmpty ? null : live.first,
            linked,
            delay,
            now,
          );
    if (!mounted) return;
    await _finish(result);
  }

  Future<void> _finish(EditResult result) async {
    if (!result.ok) {
      setState(() {
        _busy = false;
        _fault = protectionRefusal(result.reason);
      });
      return;
    }
    // Push bundle to update NetworkControls (requireVpn, guardUpstreams)
    // after protection level changes.
    try {
      final bundle = await ref.read(policyRepoProvider).readBundle();
      if (bundle.isNotEmpty) {
        await LockinLog.measure(
          'protection_bundle_push',
          () => defaultDeviceApi().pushBundle(bundle),
        );
      }
    } catch (_) {}
    if (!mounted) return;
    final done = widget.onDone;
    if (done != null) {
      done();
    } else {
      settingsBack(context);
    }
  }

  Future<EditResult> _turnOnOne(WayForm? way, bool linked, int delay, int now) {
    final repo = ref.read(commitmentRepoProvider);
    final buddy = way != null && way.buddy && linked;
    return repo.turnOn(
      passphrase: way != null && way.passphrase ? way.pass.text.trim() : '',
      sentence: way != null && way.sentence ? way.sentenceText.text.trim() : '',
      buddy: buddy,
      delayMinutes: delay,
      nowUnixMs: now,
      typedLength: way != null && way.random
          ? int.parse(way.length.text.trim())
          : 0,
      passphraseWindowStart:
          way != null && way.passphrase && way.passphraseWindow
          ? way.passStart
          : -1,
      passphraseWindowEnd: way?.passEnd ?? 0,
      passphraseWindowDays: dayMask(way?.passDays ?? const <int>{}),
      buddyWindowStart: way != null && buddy && way.buddyWindow
          ? way.buddyStart
          : -1,
      buddyWindowEnd: way?.buddyEnd ?? 0,
      buddyWindowDays: dayMask(way?.buddyDays ?? const <int>{}),
    );
  }

  Future<void> _pickDate() async {
    final current =
        _activateAt ?? defaultActivation(ref.read(settingsClockProvider)());
    final today = DateTime.now();
    final first = DateTime(today.year, today.month, today.day);
    final initial = current.isBefore(first) ? first : current;
    final picked = await showDatePicker(
      context: context,
      initialDate: initial,
      firstDate: first,
      lastDate: DateTime(today.year + 2, today.month, today.day),
    );
    if (picked == null || !mounted) return;
    setState(() {
      _activateAt = DateTime(
        picked.year,
        picked.month,
        picked.day,
        current.hour,
        current.minute,
      );
      _fault = null;
    });
  }

  Future<void> _pickTime() async {
    final current =
        _activateAt ?? defaultActivation(ref.read(settingsClockProvider)());
    final minute = await pickClock(context, current.hour * 60 + current.minute);
    if (minute == null || !mounted) return;
    setState(() {
      _activateAt = DateTime(
        current.year,
        current.month,
        current.day,
        minute ~/ 60,
        minute % 60,
      );
      _fault = null;
    });
  }

  void _back() {
    final back = widget.onBack;
    if (back != null) {
      back();
    } else {
      settingsBack(context);
    }
  }

  String _summary(bool linked, int delay) =>
      waysSummaryLine(_ways, linked: linked, delayMinutes: delay);

  Widget _card(WayForm way, {required bool linked, required String? name}) =>
      buildUnlockWayCard(
        context: context,
        way: way,
        index: _ways.indexOf(way),
        canRemove: _ways.length >= 2,
        onRemove: () => _remove(way),
        linked: linked,
        buddyName: name,
        onRefresh: () => setState(() {}),
      );

  @override
  Widget build(BuildContext context) {
    final device = _device;
    final commitment = _commitment;
    if (device == null || commitment == null) {
      return LockinScaffold(
        title: widget.title,
        onBack: _back,
        body: Center(
          child: Text(_fault ?? 'Reading ${PlatformCapabilities.deviceNoun}.'),
        ),
      );
    }
    final ledger = ref.watch(buddyLedgerProvider);
    final linked = buddyLinked(ledger);
    final delay = int.parse(_delayId);
    final owner = PlatformCapabilities.isMacOS
        ? macDaemonRunning(device)
        : device.provisioning.deviceOwner;
    final live = _live(linked);
    final ready =
        (live.isNotEmpty || delay > 0) &&
        live.every((way) => way.ready(linked));
    final name = ledger.partnership.partnerDisplayName;
    final shown = name.isEmpty ? null : name;
    final shields = shieldLines(
      deviceLockLevel(commitment).protections,
      owner: owner,
      accessibility: device.permissions.accessibility,
      forLinux: PlatformCapabilities.isLinux,
      forMacos: PlatformCapabilities.isMacOS,
      forIos: PlatformCapabilities.isIOS,
    );
    final ownerHelp = PlatformCapabilities.supportsDeviceOwner;
    return ProtectionSetupScreen(
      title: widget.title,
      onBack: _back,
      skipLabel: widget.onSkip == null ? null : 'Not now',
      onSkip: widget.onSkip,
      passphrase: false,
      buddy: false,
      buddyLinked: linked,
      buddyName: shown,
      delayId: _delayId,
      delays: waitChoices,
      summary: _summary(linked, delay),
      shields: shields,
      ownerNote: !ownerHelp || owner
          ? (PlatformCapabilities.isMacOS && !owner
                ? 'Install the Mac daemon to lock every line above.'
                : PlatformCapabilities.isIOS &&
                      !device.permissions.accessibility
                ? 'Allow Screen Time to lock every line above.'
                : null)
          : 'Set up device owner to lock every line above.',
      onOwner: !ownerHelp || owner
          ? null
          : () => unawaited(openDeviceOwnerHelp(context, shields)),
      ways: [for (final way in _ways) _card(way, linked: linked, name: shown)],
      onAddWay: _addWay,
      onQr: (_) => unawaited(context.push('/settings/qr')),
      fault: _fault,
      busy: _busy,
      canTurnOn: ready,
      onPair: () => unawaited(context.push('/buddy/pair')),
      onDelay: (id) => setState(() => _delayId = id),
      onTurnOn: () => unawaited(_turnOn(linked)),
      primaryLabel: _later ? 'Schedule' : 'Turn On Protection',
      busyLabel: _later ? 'Scheduling' : 'Turning on',
      later: TurnOnLaterSection(
        on: _later,
        dateLabel: _later && _activateAt != null
            ? activationDateLabel(_activateAt!)
            : null,
        timeLabel: _later && _activateAt != null
            ? activationTimeLabel(_activateAt!)
            : null,
        onChanged: (value) {
          setState(() {
            _later = value;
            _fault = null;
            _activateAt = value
                ? (_activateAt ??
                      defaultActivation(ref.read(settingsClockProvider)()))
                : _activateAt;
          });
        },
        onDate: () => unawaited(_pickDate()),
        onTime: () => unawaited(_pickTime()),
      ),
    );
  }
}
