import 'dart:async';

import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

import '../data/edit_result.dart';
import '../data/providers.dart';
import '../rules/decode.dart';
import 'calendar_bridge.dart';
import 'calendar_config.dart';
import 'settings_page.dart';

class CalendarSettingsPage extends ConsumerStatefulWidget {
  const CalendarSettingsPage({super.key, this.bridge = const CalendarBridge()});

  final CalendarBridge bridge;

  @override
  ConsumerState<CalendarSettingsPage> createState() =>
      _CalendarSettingsPageState();
}

class _CalendarSettingsPageState extends ConsumerState<CalendarSettingsPage> {
  CalendarSettings _settings = const CalendarSettings();
  List<CalendarAccount> _calendars = const [];
  List<CalendarAppChoice> _apps = const [];
  String? _fault;
  var _ready = false;

  @override
  void initState() {
    super.initState();
    unawaited(_load());
  }

  Future<void> _load() async {
    String? fault;
    var settings = const CalendarSettings();
    try {
      settings = await _readSettings();
    } catch (error) {
      fault = 'Could not read calendar settings. ${shownError(error)}';
    }
    final apps = await _appsOnPhone();
    var calendars = const <CalendarAccount>[];
    try {
      calendars = await widget.bridge.listCalendars();
    } catch (error) {
      fault = shownError(error);
    }
    if (!mounted) return;
    setState(() {
      _settings = settings;
      _apps = apps;
      _calendars = calendars;
      _fault = fault;
      _ready = true;
    });
  }

  Future<List<CalendarAppChoice>> _appsOnPhone() async {
    try {
      final listed = decodeApps(
        await ref.read(deviceRepoProvider).installedApps(),
      );
      return [
        for (final app in listed.apps)
          CalendarAppChoice(
            packageId: app.packageName,
            label: app.label.isEmpty ? app.packageName : app.label,
          ),
      ];
    } catch (_) {
      return const [];
    }
  }

  Future<CalendarSettings> _readSettings() async {
    final bundle = decodeBundle(
      await ref.read(policyRepoProvider).readBundle(),
    );
    if (!bundle.hasCalendar()) return const CalendarSettings();
    return settingsFromCalendar(bundle.calendar);
  }

  Future<void> _save(CalendarSettings next) async {
    setState(() => _settings = next);
    try {
      final repo = ref.read(policyRepoProvider);
      final bundle = decodeBundle(await repo.readBundle());
      final previous = bundle.hasCalendar()
          ? bundle.calendar
          : CalendarConfig();
      bundle.calendar = calendarConfigFromSettings(next, previous);
      final saved = await repo.restoreBundle(bundle.writeToBuffer());
      if (!mounted) return;
      if (!saved.ok) {
        setState(() => _fault = _saveFault(saved));
      }
    } catch (error) {
      if (!mounted) return;
      setState(
        () => _fault = 'Calendar settings were not saved. ${shownError(error)}',
      );
    }
  }

  String _saveFault(EditResult saved) {
    final reason = saved.reason?.trim();
    if (reason != null && reason.isNotEmpty) return shownError(reason);
    final sentence = saved.sentence?.trim();
    if (sentence != null && sentence.isNotEmpty) return sentence;
    return 'Calendar settings need an unlock.';
  }

  Future<void> _access() async {
    try {
      await widget.bridge.requestAccess();
      await _load();
    } catch (error) {
      if (!mounted) return;
      setState(() => _fault = shownError(error));
    }
  }

  @override
  Widget build(BuildContext context) {
    if (!_ready) {
      return LockinScaffold(
        title: 'Calendar',
        onBack: () => settingsBack(context),
        body: const LockinBusy(label: 'Reading calendars.'),
      );
    }
    return CalendarSettingsScreen(
      initial: _settings,
      calendars: _calendars,
      apps: _apps,
      fault: _fault,
      onChanged: (next) => unawaited(_save(next)),
      onRequestAccess: () => unawaited(_access()),
      onBack: () => settingsBack(context),
    );
  }
}

class CalendarQuickLogPage extends StatefulWidget {
  const CalendarQuickLogPage({super.key, this.bridge = const CalendarBridge()});

  final CalendarBridge bridge;

  @override
  State<CalendarQuickLogPage> createState() => _CalendarQuickLogPageState();
}

class _CalendarQuickLogPageState extends State<CalendarQuickLogPage> {
  List<CalendarGap> _gaps = const [];
  List<CalendarActual> _entries = const [];
  String? _fault;

  @override
  void initState() {
    super.initState();
    unawaited(_load());
  }

  Future<void> _load() async {
    try {
      await widget.bridge.refresh();
      final day = await widget.bridge.daySummary(
        DateTime.now().millisecondsSinceEpoch,
      );
      if (!mounted) return;
      setState(() {
        _gaps = day.gaps;
        _entries = day.entries;
        _fault = null;
      });
    } catch (error) {
      if (!mounted) return;
      setState(() => _fault = shownError(error));
    }
  }

  Future<void> _fill(CalendarFill fill) async {
    await widget.bridge.writeEntry(fill);
    await _load();
  }

  Future<void> _edit(CalendarActual next) async {
    await widget.bridge.writeEntry(
      CalendarFill(
        startMs: next.startMs,
        endMs: next.endMs,
        title: next.title,
        note: next.note,
      ),
      eventId: next.eventId,
    );
    await _load();
  }

  void _back() {
    if (context.canPop()) {
      context.pop();
      return;
    }
    context.go('/');
  }

  @override
  Widget build(BuildContext context) {
    return CalendarQuickLogScreen(
      gaps: _gaps,
      entries: _entries,
      fault: _fault,
      onFill: _fill,
      onEdit: _edit,
      onRefresh: () => unawaited(_load()),
      onBack: _back,
    );
  }
}
