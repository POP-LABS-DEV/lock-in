import 'dart:async';

import 'package:file_picker/file_picker.dart';
import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:lockin_enforcer/lockin_enforcer.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

import '../data/providers.dart';
import '../enforcer_provider.dart';
import '../settings/edit_challenge_page.dart';
import 'cross_device_apps.dart';
import 'decode.dart';
import 'edit_outcome.dart';
import 'save_alarm.dart';

class AlarmsPage extends ConsumerStatefulWidget {
  const AlarmsPage({super.key});

  @override
  ConsumerState<AlarmsPage> createState() => _AlarmsPageState();
}

class _AlarmsPageState extends ConsumerState<AlarmsPage> {
  List<AlarmRow> _rows = const [];
  String? _notice;
  bool _ready = false;

  @override
  void initState() {
    super.initState();
    unawaited(_load());
  }

  Future<void> _load() async {
    try {
      final repo = ref.read(policyRepoProvider);
      final plans = decodeAlarms(await repo.readAlarms());
      final bundle = decodeBundle(await repo.readBundle());
      final profiles = alarmProfileTitles(bundle);
      final signals = alarmSignals(bundle);
      final usage = await _usageAccess();
      if (!mounted) return;
      setState(() {
        _rows = [
          for (final plan in plans.plans)
            alarmRow(
              alarmDraftFrom(plan, profiles: profiles, signals: signals),
              usageAccess: usage,
            ),
        ];
        _ready = true;
      });
    } catch (error) {
      if (!mounted) return;
      setState(() {
        _ready = true;
        _notice = 'Alarms were not loaded. $error';
      });
    }
  }

  Future<bool> _usageAccess() async {
    try {
      final bytes = await ref.read(deviceRepoProvider).state();
      if (bytes.isEmpty) return false;
      return DeviceState.fromBuffer(bytes).permissions.usageAccess;
    } catch (_) {
      return false;
    }
  }

  Future<void> _setEnabled(String id, bool enabled) async {
    try {
      final repo = ref.read(policyRepoProvider);
      final plans = decodeAlarms(await repo.readAlarms());
      if (!plans.plans.any((plan) => plan.id == id)) {
        if (!mounted) return;
        setState(() {
          _notice = 'That alarm was not changed. It is not in the saved list.';
        });
        return;
      }
      final next = [
        for (final plan in plans.plans)
          if (plan.id == id) (plan.deepCopy()..enabled = enabled) else plan,
      ];
      final result = await repo.applyAlarms(
        AlarmPlans(plans: next).writeToBuffer(),
      );
      if (!mounted) return;
      final kind = result.kind;
      if (kind != null) {
        openGrant(context, kind);
      } else if (result.challengeId != null) {
        await openHeldEdit(context, result);
      } else {
        final line = refusalLine(
          result,
          enabled ? 'Turning this alarm on' : 'Turning this alarm off',
        );
        if (line != null && mounted) setState(() => _notice = line);
      }
    } catch (error) {
      if (!mounted) return;
      setState(() => _notice = 'That alarm was not changed. $error');
    }
    if (mounted) await _load();
  }

  Future<void> _open(String? id) async {
    final location = id == null || id.isEmpty
        ? '/rules/alarms/edit'
        : '/rules/alarms/edit?id=$id';
    await context.push(location);
    if (mounted) await _load();
  }

  @override
  Widget build(BuildContext context) {
    if (!_ready) return const SizedBox.shrink();
    return AlarmsScreen(
      alarms: _rows,
      notice: _notice,
      onBack: () => context.pop(),
      onAdd: () => unawaited(_open(null)),
      onOpen: (id) => unawaited(_open(id)),
      onEnabled: (id, enabled) => unawaited(_setEnabled(id, enabled)),
    );
  }
}

String _soundLabel(AlarmSoundOption sound) {
  final name = (sound.name ?? '').trim();
  return name.isEmpty ? (sound.uuid ?? '') : name;
}

/// The unlock that disarms one alarm. The barriers are the ones a queued change
/// uses; only the outcome differs. Protection and the other alarms stay as they
/// are, and the alarm rings again the next time it is saved.
class AlarmDisarmPage extends ConsumerStatefulWidget {
  const AlarmDisarmPage({super.key, required this.planId});

  final String planId;

  @override
  ConsumerState<AlarmDisarmPage> createState() => _AlarmDisarmPageState();
}

class _AlarmDisarmPageState extends ConsumerState<AlarmDisarmPage> {
  String? _title;

  @override
  void initState() {
    super.initState();
    unawaited(_load());
  }

  Future<void> _load() async {
    String? title;
    try {
      final plans = decodeAlarms(
        await ref.read(policyRepoProvider).readAlarms(),
      );
      final match = plans.plans.where((plan) => plan.id == widget.planId);
      if (match.isNotEmpty && match.first.hasRing()) {
        final name = match.first.ring.title.trim();
        if (name.isNotEmpty) title = name;
      }
    } catch (_) {
      title = null;
    }
    if (!mounted) return;
    setState(() => _title = title);
  }

  Future<int> _disarm(AlarmUnlockProof proof) async {
    return ref.read(policyRepoProvider).disableAlarm(widget.planId, proof);
  }

  @override
  Widget build(BuildContext context) {
    final name = _title;
    return EditChallengePage(
      editId: '',
      kind: 'ALARM',
      sentence: name == null
          ? 'Disarming this alarm stops it ringing.'
          : 'Disarming "$name" stops it ringing.',
      onUnlock: _disarm,
    );
  }
}

class AlarmEditPage extends ConsumerStatefulWidget {
  const AlarmEditPage({super.key, this.alarmId});

  final String? alarmId;

  @override
  ConsumerState<AlarmEditPage> createState() => _AlarmEditPageState();
}

class _AlarmEditPageState extends ConsumerState<AlarmEditPage> {
  AlarmDraft? _draft;
  List<AlarmPlan> _plans = const [];
  Map<String, String> _profiles = const {};
  List<AlarmSignalChoice> _signals = const [];
  List<AlarmSoundChoice> _sounds = const [];
  String? _error;
  bool _ready = false;

  @override
  void initState() {
    super.initState();
    unawaited(_load());
  }

  Future<void> _load() async {
    try {
      final repo = ref.read(policyRepoProvider);
      final plans = decodeAlarms(await repo.readAlarms());
      final bundle = decodeBundle(await repo.readBundle());
      _profiles = alarmProfileTitles(bundle);
      _signals = alarmSignals(bundle);
      _sounds = await _loadSounds();
      final faces = await loadAppFaces(ref);
      final id = widget.alarmId;
      AlarmDraft? draft;
      if (id != null && id.isNotEmpty) {
        final match = plans.plans.where((plan) => plan.id == id);
        if (match.isEmpty) {
          if (!mounted) return;
          setState(() {
            _ready = true;
            _error = 'That alarm was not opened. It is not in the saved list.';
          });
          return;
        }
        draft = alarmDraftFrom(
          match.first,
          profiles: _profiles,
          signals: _signals,
          icons: faces.icons,
        );
      } else {
        draft = AlarmDraft(
          id: 'alarm-${DateTime.now().microsecondsSinceEpoch}',
        );
      }
      if (!mounted) return;
      setState(() {
        _plans = [...plans.plans];
        _draft = draft;
        _ready = true;
      });
    } catch (error) {
      if (!mounted) return;
      setState(() {
        _ready = true;
        _error = 'This alarm was not loaded. $error';
      });
    }
  }

  Future<List<AlarmSoundChoice>> _loadSounds() async {
    try {
      final stored = await ref.read(policyRepoProvider).listAlarmSounds();
      return [
        for (final sound in stored)
          if ((sound.uuid ?? '').isNotEmpty)
            AlarmSoundChoice(uuid: sound.uuid!, name: _soundLabel(sound)),
      ];
    } catch (_) {
      return const [];
    }
  }

  /// Picks a file, caps it, checks it decodes, and copies it into the private
  /// store. The alarm stores the uuid, never a path.
  Future<AlarmSoundChoice?> _addSound() async {
    final picked = await FilePicker.pickFiles(type: FileType.audio);
    if (picked.isEmpty) return null;
    final file = picked.first;
    final bytes = await file.readAsBytes();
    if (bytes.isEmpty) return null;
    final ext = (file.extension ?? '').toLowerCase();
    final name = file.name;
    try {
      final uuid = await ref
          .read(policyRepoProvider)
          .addAlarmSound(bytes, ext: ext, name: name);
      return AlarmSoundChoice(uuid: uuid, name: name);
    } on PlatformException catch (error) {
      throw Exception(_soundRefusal(error.message ?? ''));
    }
  }

  /// The core answers in tokens. These are the two a pick can hit.
  String _soundRefusal(String reason) {
    if (reason.contains('sound_too_big')) {
      return 'That file is over 10 MB. Pick a shorter sound.';
    }
    if (reason.contains('bad_sound_ext')) {
      return 'That file has no sound extension. Pick an audio file.';
    }
    return reason;
  }

  Future<bool> _removeSound(String uuid) async {
    await ref.read(policyRepoProvider).removeAlarmSound(uuid);
    return true;
  }

  Future<void> _preview(String soundId, int volumePercent) async {
    try {
      await ref.read(enforcerProvider).previewAlarm(soundId, volumePercent);
    } on PlatformException catch (error) {
      throw error.message ?? 'That alarm sound did not play.';
    }
  }

  void _stopPreview() {
    unawaited(ref.read(enforcerProvider).stopAlarmPreview());
  }

  Future<void> _write(List<AlarmPlan> plans, String what) async {
    final result = await ref
        .read(policyRepoProvider)
        .applyAlarms(AlarmPlans(plans: plans).writeToBuffer());
    if (!mounted) return;
    final kind = result.kind;
    if (kind != null) {
      openGrant(context, kind);
      return;
    }
    if (result.challengeId != null) {
      final done = await openHeldEdit(context, result);
      if (!mounted) return;
      if (done) context.pop();
      return;
    }
    final line = refusalLine(result, what);
    if (line != null) {
      setState(() => _error = line);
      return;
    }
    context.pop();
  }

  Future<void> _save(AlarmDraft draft) async {
    final local = alarmRefusal(draft);
    if (local != null) {
      setState(() => _error = local);
      return;
    }
    final next = <AlarmPlan>[
      for (final plan in _plans)
        if (plan.id != draft.id) plan,
      alarmFromDraft(
        draft,
        base: _plans.where((plan) => plan.id == draft.id).firstOrNull,
      ),
    ];
    await _write(next, 'This alarm');
  }

  Future<void> _remove() async {
    final draft = _draft;
    if (draft == null) return;
    await _write([
      for (final plan in _plans)
        if (plan.id != draft.id) plan,
    ], 'Removing this alarm');
  }

  @override
  Widget build(BuildContext context) {
    final draft = _draft;
    if (!_ready || draft == null) {
      return LockinScaffold(
        title: 'Edit alarm',
        onBack: () => context.pop(),
        body: NoticeBanner(
          message: _error ?? 'Loading this alarm.',
          tone: _error == null ? NoticeTone.info : NoticeTone.warning,
        ),
      );
    }
    return AlarmEditorScreen(
      draft: draft,
      profiles: _profiles,
      signals: _signals,
      sounds: _sounds,
      error: _error,
      onBack: () => context.pop(),
      onPickApps: (current) {
        return context.push<List<RuleTarget>>('/targets', extra: current);
      },
      onAddSound: _addSound,
      onRemoveSound: _removeSound,
      onPreview: _preview,
      onStopPreview: _stopPreview,
      onSave: (next) => unawaited(_save(next)),
      onRemove: widget.alarmId == null ? null : () => unawaited(_remove()),
    );
  }
}
