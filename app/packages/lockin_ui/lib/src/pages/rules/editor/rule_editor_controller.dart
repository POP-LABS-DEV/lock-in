import 'dart:async';

import 'package:flutter/material.dart';
import 'package:lockin_proto/lockin_proto.dart';

import '../health_connect_section.dart';
import '../context_draft.dart';
import '../minute_label.dart';
import '../pack_field.dart';
import '../rule_action.dart';
import '../rule_draft.dart';
import '../rule_editor_screen.dart';
import '../rule_signal.dart';
import '../rule_target.dart';
import '../social_app_pack.dart';

part 'rule_editor_controller_draft.dart';
part 'rule_editor_controller_gate.dart';
part 'rule_editor_controller_init.dart';

/// Whole-screen editor mode. Basic shows core cards; Advanced shows everything.
enum EditorMode { basic, advanced }

const _defaultScreenSampleMs = 5000;

int _shownScreenSampleMs(int storedMs) =>
    storedMs <= 0 ? _defaultScreenSampleMs : storedMs;

String _screenSampleSecondsText(int storedMs) =>
    '${_shownScreenSampleMs(storedMs) ~/ 1000}';

/// The stored line, without trailing zeros. `0.5` and `0.75` stay decimals.
String adultLineText(double line) {
  final fixed = line.toStringAsFixed(4);
  final trimmed = fixed
      .replaceFirst(RegExp(r'0+$'), '')
      .replaceFirst(RegExp(r'\.$'), '');
  return trimmed.isEmpty ? '0' : trimmed;
}

/// Nullable version for optional cutoff fields.
String adultLineTextNullable(double? line) =>
    line == null ? '' : adultLineText(line);

/// Empty and non-numeric text is refused. A saved line is from 0 to 1.
String? adultLineRefusal(String text, String name) {
  final trimmed = text.trim();
  final line = double.tryParse(trimmed);
  if (trimmed.isEmpty || line == null) {
    return 'This $name line was not saved. Type a number from 0 to 1.';
  }
  if (line.isNaN || line < 0 || line > 1) {
    return 'This $name line was not saved. It has to be from 0 to 1.';
  }
  return null;
}

/// State and `RuleDraft` builder for [RuleEditorScreen].
///
/// Card contract: every section widget (`AppsSitesCard`, `KeywordsCard`,
/// `ScheduleCard`, `ConditionsCard`, `ActionCard`, `ExtrasCard`, `EditorLayout`)
/// takes `({required RuleEditorController controller, required RuleEditorScreen screen})`.
/// `RuleEditorScreen` calls [updateScreen] from `didUpdateWidget` so
/// `controller.screen` stays current across parent rebuilds.
class RuleEditorController extends ChangeNotifier {
  RuleEditorController(RuleEditorScreen screen) : _screen = screen {
    _initFromDraft(screen.draft);
    mode = (advancedInUse || !screen.whenEditable)
        ? EditorMode.advanced
        : EditorMode.basic;
  }

  RuleEditorScreen _screen;
  RuleEditorScreen get screen => _screen;
  bool _disposed = false;

  late List<RuleTarget> targets;
  String nowTarget = '';
  late Set<int> days;
  late int when;
  late String action;
  late bool pause;
  late int pauseSeconds;
  late bool buddy;
  late String profileId;
  late int startMinute;
  late int endMinute;
  late int limitMinutes;
  bool quotaCopy = false;
  bool quotaRedo = false;
  List<int> lineOrder = const [];
  List<int>? orderBefore;
  bool reordered = false;
  bool reorderRedo = false;
  int selectedLine = 0;

  /// Whole-screen editor mode (`Basic` vs `Advanced`).
  late EditorMode mode;

  bool childRemoved = false;
  bool removeRedo = false;
  int removedStored = -1;
  List<int>? removeOrderBefore;
  bool addPicker = false;
  List<GateAddition> additions = [];
  int? selectedAddition;
  int wrapNotAt = -1;
  int _additionSeq = 0;
  late String _ruleId;
  late int lockoutMinutes;
  late bool stopMedia;
  late bool abandonAudioFocus;
  late String laterAction;
  late int laterAfter;
  late int useMinutes;
  late int restMinutes;
  late bool screenWatch;
  late List<RuleTarget> extra;
  late List<RuleSignalClause> signals;
  String? intervalRefusal;
  late final TextEditingController titleController;
  late final TextEditingController descriptionController;
  bool customDescription = false;
  late final TextEditingController intentionController;
  late final TextEditingController scenarioAppController;
  late final TextEditingController scenarioMinutesController;
  late final TextEditingController scenarioUsedController;
  late int sampleSeconds;
  late final TextEditingController falconsController;
  late final TextEditingController fiveController;
  late final TextEditingController viceCutoffController;
  late final TextEditingController whitelistTextController;
  late final TextEditingController blacklistTextController;
  late Set<String> visionCategories;
  late List<String> keywords;
  late KeywordScanScope keywordScanScope;
  late List<String> keywordScanApps;
  late List<String> keywordExemptApps;
  late final TextEditingController keywordInputController;
  late List<RuleTarget> domainExceptions;
  late bool domainAllowlistMode;
  late bool everythingMode;
  late List<RuleTarget> appExclusions;
  late bool blockAtDns;
  late bool showDomainOptions;
  late final TextEditingController exceptionInputController;
  late bool suspendPackage;
  late bool lockoutRestOfDay;
  late Set<String> lychnikonRoutines;
  late bool lychnikonPenaltyEnabled;
  late int lychnikonPenaltyDays;
  late bool lychnikonFailClosed;
  late List<CalorieRangeCheck> healthCalorieChecks;
  late int? healthMaxDaysSinceWorkout;
  late bool healthFailClosed;
  late int wearableWindowMinutes;
  late int? wearableMinBpm;
  late bool wearableFailClosed;
  late int? drivingWarnHoldS;
  late int? drivingPunishHoldS;
  late bool drivingUseCap;
  late bool drivingUseLimit;
  late bool drivingFailClosed;
  late int? calendarGapMinutes;
  late int? calendarUnloggedMinutes;
  late bool calendarFailClosed;
  late Set<String> locationPlaceIds;
  late LocationRuleMode locationMode;
  late int locationDwellMinutes;
  late bool locationFailClosed;
  late Set<String> networkIds;
  late bool networkIncludeUnknownWifi;
  late bool networkIncludeOffline;
  late NetworkRuleMode networkMode;
  late bool networkFailClosed;
  late Set<String> bluetoothDeviceIds;
  late BluetoothRuleMode bluetoothMode;
  late bool bluetoothFailClosed;
  late QuotaMetric quotaMetric;
  late QuotaWindow quotaWindow;
  late int quotaRollingMinutes;
  late QuotaDirection quotaDirection;
  late QuotaPool quotaPool;
  late bool quotaCountMedia;
  late List<RuleTarget> goalTargets;
  late List<RuleTarget> socialAppExceptions;
  late String redirectName;
  late String redirectSurfaceKey;
  late String redirectExtensionId;
  final Map<String, TextEditingController> packText = {};
  final Map<String, String> packKey = {};

  void updateScreen(RuleEditorScreen next) {
    final previewChanged =
        next.preview != _screen.preview ||
        next.replayDays != _screen.replayDays;
    _screen = next;
    if (previewChanged) {
      notifyListeners();
    }
  }

  /// Assigns the latest screen without notifying. Used from didUpdateWidget.
  void replaceScreen(RuleEditorScreen next) {
    _screen = next;
  }

  void notifyChanged() => notifyListeners();

  void setCustomDescription(bool enabled) {
    if (customDescription == enabled) return;
    customDescription = enabled;
    notifyListeners();
  }

  void setMode(EditorMode next) {
    if (mode == next) return;
    mode = next;
    notifyListeners();
  }

  void update(VoidCallback fn) {
    fn();
    notifyListeners();
  }

  Future<void> addApps() async {
    final add = _screen.onAddApp;
    if (add == null) return;
    final picked = await add(targets);
    if (_disposed || picked == null) return;
    targets
      ..clear()
      ..addAll(picked);
    if (hasWebTargets()) showDomainOptions = true;
    notifyListeners();
  }

  Future<void> leaveAppsOut() async {
    final add = _screen.onAddApp;
    if (add == null) return;
    final picked = await add(appExclusions);
    if (_disposed || picked == null) return;
    appExclusions = [...picked];
    notifyListeners();
  }

  Future<void> pickGoalTargets() async {
    final pick = _screen.onPickGoalTargets;
    if (pick == null) return;
    final picked = await pick(goalTargets);
    if (_disposed || picked == null) return;
    goalTargets = picked;
    notifyListeners();
  }

  void save() {
    if (!_validateVisionLines()) return;
    if (addBlocked) return;
    intervalRefusal = null;
    notifyListeners();
    _screen.onSave?.call(draft);
  }

  void preview() {
    if (!_validateVisionLines()) return;
    intervalRefusal = null;
    notifyListeners();
    final selected = targets.any((t) => t.package == nowTarget)
        ? nowTarget
        : (targets.isEmpty ? '' : targets.first.package);
    _screen.onPreview?.call(draft, selected);
  }

  void replay() {
    if (!_validateVisionLines()) return;
    intervalRefusal = null;
    notifyListeners();
    _screen.onReplay?.call(draft);
  }

  void useForMinutes() {
    final appId = scenarioAppController.text.trim();
    final minutes = int.tryParse(scenarioMinutesController.text.trim());
    final usedText = scenarioUsedController.text.trim();
    final used = usedText.isEmpty ? null : int.tryParse(usedText);
    if (appId.isEmpty || minutes == null || minutes <= 0) return;
    if (usedText.isNotEmpty && (used == null || used < 0)) return;
    _screen.onUseForMinutes?.call(draft, appId, minutes, used);
  }

  @override
  void dispose() {
    _disposed = true;
    titleController.dispose();
    descriptionController.dispose();
    intentionController.dispose();
    scenarioAppController.dispose();
    scenarioMinutesController.dispose();
    scenarioUsedController.dispose();
    falconsController.dispose();
    fiveController.dispose();
    viceCutoffController.dispose();
    whitelistTextController.dispose();
    blacklistTextController.dispose();
    keywordInputController.dispose();
    exceptionInputController.dispose();
    for (final controller in packText.values) {
      controller.dispose();
    }
    super.dispose();
  }
}
