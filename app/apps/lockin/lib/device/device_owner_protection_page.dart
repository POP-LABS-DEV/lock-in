import 'dart:async';
import 'dart:typed_data';

import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

import '../buddy/buddy_provider.dart';
import '../data/providers.dart';
import '../settings/clock.dart';
import '../settings/settings_page.dart';
import 'facts.dart';
import 'protection_facts.dart';
import 'remembered_setup.dart';
import 'way_form.dart';
import 'way_form_view.dart';

/// Dedicated Device Owner protection setup using the exact same Way/Wait builder
/// as Turn On Protection. Editable only while general protection is off.
class DeviceOwnerProtectionPage extends ConsumerStatefulWidget {
  const DeviceOwnerProtectionPage({super.key, this.onBack});

  final VoidCallback? onBack;

  @override
  ConsumerState<DeviceOwnerProtectionPage> createState() =>
      _DeviceOwnerProtectionPageState();
}

class _DeviceOwnerProtectionPageState
    extends ConsumerState<DeviceOwnerProtectionPage> {
  final _ways = <WayForm>[WayForm('way-1')];
  Commitment? _commitment;
  String? _fault;
  var _busy = false;
  var _next = 2;
  var _delayId = '0';

  @override
  void initState() {
    super.initState();
    _ways.first.listen(_changed);
    unawaited(_load());
  }

  @override
  void dispose() {
    for (final way in _ways) {
      way.dispose();
    }
    super.dispose();
  }

  void _goBack() {
    final back = widget.onBack;
    if (back != null) {
      back();
      return;
    }
    settingsBack(context);
  }

  void _changed() {
    if (mounted) setState(() => _fault = null);
  }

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
      final commitmentBytes = await ref.read(commitmentRepoProvider).read();
      if (!mounted) return;
      final commitment = decodeCommitment(commitmentBytes);
      final level = deviceLockLevel(commitment);
      final setup = level.hasDecommissionUnlock()
          ? waysFromStack(
              level.decommissionUnlock,
              level.decommissionDelayMinutes,
              choices: decommissionWaitChoices,
            )
          : (level.decommissionDelayMinutes > 0
                ? waysFromStack(
                    BarrierStack(),
                    level.decommissionDelayMinutes,
                    choices: decommissionWaitChoices,
                  )
                : null);
      setState(() {
        _commitment = commitment;
        _fault = null;
        if (setup != null) _showRemembered(setup);
      });
    } catch (_) {
      if (!mounted) return;
      setState(() => _fault = 'Could not read Device Owner protection.');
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

  Future<void> _save(bool linked) async {
    if (_busy) return;
    final delay = int.parse(_delayId);
    final plan = protectionWaysPlan(
      ways: _ways,
      delayMinutes: delay,
      linked: linked,
    );
    setState(() {
      _busy = true;
      _fault = null;
    });
    final now = ref.read(settingsClockProvider)();
    final result = await ref
        .read(policyRepoProvider)
        .saveDecommissionProtectionPlan(plan, clear: false, nowUnixMs: now);
    if (!mounted) return;
    setState(() => _busy = false);
    if (result.ok) {
      _goBack();
      return;
    }
    setState(() {
      _fault = result.reason == 'already_on'
          ? 'Turn protection off before editing Device Owner protection.'
          : protectionRefusal(result.reason);
    });
  }

  Future<void> _reset() async {
    if (_busy) return;
    setState(() {
      _busy = true;
      _fault = null;
    });
    final now = ref.read(settingsClockProvider)();
    final result = await ref
        .read(policyRepoProvider)
        .saveDecommissionProtectionPlan(
          Uint8List(0),
          clear: true,
          nowUnixMs: now,
        );
    if (!mounted) return;
    setState(() => _busy = false);
    if (result.ok) {
      _goBack();
      return;
    }
    setState(() {
      _fault = result.reason == 'already_on'
          ? 'Turn protection off before resetting Device Owner protection.'
          : protectionRefusal(result.reason);
    });
  }

  @override
  Widget build(BuildContext context) {
    final commitment = _commitment;
    if (commitment == null) {
      return LockinScaffold(
        title: 'Device Owner Protection',
        onBack: _goBack,
        body: Center(child: Text(_fault ?? 'Reading Device Owner protection.')),
      );
    }

    final on = protectionOn(commitment);
    final level = on ? activeLevel(commitment) : deviceLockLevel(commitment);
    final hasCustom = hasDecommissionLayer(level);

    if (on) {
      final palette = LockinPalette.of(context);
      final summary = decommissionProtectionSummary(level);
      return LockinScaffold(
        title: 'Device Owner Protection',
        onBack: _goBack,
        footer: LockinButton(
          label: 'Go to Device Protection',
          kind: LockinButtonKind.secondary,
          onPressed: _goBack,
        ),
        body: LockinList(
          children: [
            LockinCard(
              glow: palette.accent,
              padding: const EdgeInsets.all(18),
              child: Row(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  const IconBadge(
                    icon: Icons.lock_outline_rounded,
                    tone: LockinTone.accent,
                    tinted: true,
                    size: 44,
                  ),
                  const SizedBox(width: 14),
                  Expanded(
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: [
                        Text(
                          'Locked while protection is on',
                          style: LockinType.title(palette),
                        ),
                        const SizedBox(height: 4),
                        Text(
                          'Turn off general protection to add, change, or clear Device Owner protection.',
                          style: LockinType.body(palette),
                        ),
                      ],
                    ),
                  ),
                ],
              ),
            ),
            const SectionLabel(text: 'Current Setup'),
            LockinCard(
              padding: const EdgeInsets.all(16),
              child: Row(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  IconBadge(
                    icon: hasCustom
                        ? Icons.admin_panel_settings_outlined
                        : Icons.shield_outlined,
                    tone: hasCustom ? LockinTone.accent : LockinTone.neutral,
                    size: 38,
                  ),
                  const SizedBox(width: 12),
                  Expanded(
                    child: Text(summary, style: LockinType.body(palette)),
                  ),
                ],
              ),
            ),
            if (hasCustom)
              const NoticeBanner(
                message: 'Removing Device Owner requires passing your general protection barrier and this Device Owner barrier.',
              ),
          ],
        ),
      );
    }

    final ledger = ref.watch(buddyLedgerProvider);
    final linked = buddyLinked(ledger);
    final delay = int.parse(_delayId);
    final live = _ways.where((way) => way.nonempty(linked)).toList();
    final ready =
        (live.isNotEmpty || delay > 0) &&
        live.every((way) => way.ready(linked));
    final name = ledger.partnership.partnerDisplayName;
    final shown = name.isEmpty ? null : name;

    return ProtectionSetupScreen(
      title: 'Device Owner Protection',
      heroTitle: 'Extra Device Owner barrier',
      heroBody: 'Add an extra unlock step or wait before Device Owner can be removed. Only editable when protection is off.',
      waysHeading: 'To Remove Device Owner',
      showGuards: false,
      onBack: _goBack,
      passphrase: false,
      buddy: false,
      buddyLinked: linked,
      buddyName: shown,
      delayId: _delayId,
      delays: decommissionWaitChoices,
      summary: waysSummaryLine(
        _ways,
        linked: linked,
        delayMinutes: delay,
      ).replaceFirst('Off will take', 'Removing Device Owner will add'),
      shields: const [],
      ways: [
        for (var i = 0; i < _ways.length; i++)
          buildUnlockWayCard(
            context: context,
            way: _ways[i],
            index: i,
            canRemove: _ways.length >= 2,
            onRemove: () => _remove(_ways[i]),
            linked: linked,
            buddyName: shown,
            onRefresh: () => setState(() {}),
          ),
      ],
      onAddWay: _addWay,
      fault: _fault,
      busy: _busy,
      canTurnOn: ready,
      onPair: () => unawaited(context.push('/buddy/pair')),
      onDelay: (id) => setState(() => _delayId = id),
      onTurnOn: () => unawaited(_save(linked)),
      primaryLabel: 'Save Device Owner Protection',
      busyLabel: 'Saving',
      skipLabel: hasCustom ? 'Reset to general protection' : null,
      onSkip: hasCustom ? () => unawaited(_reset()) : null,
    );
  }
}
