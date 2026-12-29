part of 'rule_editor_controller.dart';

extension RuleEditorControllerInit on RuleEditorController {
  void _initFromDraft(RuleDraft draft) {
    _ruleId = draft.id.isEmpty
        ? 'rule-${DateTime.now().microsecondsSinceEpoch}'
        : draft.id;
    additions = [...draft.additions];
    final shown = {for (final field in _screen.packFields) field.id};
    targets = [
      for (final target in draft.targets)
        if (_appPick(target, shown)) target,
    ];
    extra = [
      for (final target in draft.targets)
        if (!_appPick(target, shown) &&
            !shown.contains('${target.extensionId}/${target.kind}'))
          target,
    ];
    days = {...draft.days};
    when = draft.when;
    action = draft.action;
    pause = draft.pause;
    pauseSeconds = draft.pauseSeconds;
    buddy = draft.buddy;
    profileId = draft.profileId;
    socialAppExceptions = [...draft.socialAppExceptions];
    redirectName = draft.redirectName;
    redirectSurfaceKey = draft.redirectSurfaceKey;
    redirectExtensionId = draft.redirectExtensionId;
    startMinute = draft.startMinute;
    endMinute = draft.endMinute;
    limitMinutes = draft.limitMinutes;
    lockoutMinutes = draft.lockoutMinutes;
    stopMedia = draft.stopMedia;
    abandonAudioFocus = draft.abandonAudioFocus;
    laterAction =
        draft.laterAction == 'launch' ||
            draft.laterAction == 'close' ||
            draft.laterAction == 'suspend'
        ? draft.laterAction
        : '';
    laterAfter = draft.laterAfter;
    useMinutes = draft.useMinutes;
    restMinutes = draft.restMinutes;
    screenWatch = draft.screenWatch;
    signals = [
      for (final clause in draft.signals) clause.labeled(_screen.signalChoices),
    ];
    intentionController = TextEditingController(text: draft.intention);
    titleController = TextEditingController(text: draft.title);
    final firstApp = targets.isEmpty ? '' : targets.first.package;
    nowTarget = firstApp;
    scenarioAppController = TextEditingController(text: firstApp);
    scenarioMinutesController = TextEditingController();
    scenarioUsedController = TextEditingController();
    sampleSeconds =
        int.tryParse(_screenSampleSecondsText(draft.sampleIntervalMs)) ?? 10;
    falconsController = TextEditingController(
      text: adultLineTextNullable(draft.falconsLine),
    );
    fiveController = TextEditingController(
      text: adultLineTextNullable(draft.fiveClassLine),
    );
    viceCutoffController = TextEditingController(
      text: adultLineTextNullable(draft.viceCutoff),
    );
    whitelistTextController = TextEditingController(
      text: draft.visionAppWhitelist.join(', '),
    );
    blacklistTextController = TextEditingController(
      text: draft.visionAppBlacklist.join(', '),
    );
    visionCategories = {...draft.visionCategories};
    keywords = [...draft.keywords];
    keywordScanScope = draft.keywordScanScope;
    keywordScanApps = [...draft.keywordScanApps];
    keywordExemptApps = [...draft.keywordExemptApps];
    keywordInputController = TextEditingController();
    domainExceptions = [...draft.domainExceptions];
    domainAllowlistMode = draft.domainAllowlistMode;
    everythingMode = draft.everythingMode;
    appExclusions = [...draft.appExclusions];
    blockAtDns = draft.blockAtDns;
    showDomainOptions =
        domainAllowlistMode || domainExceptions.isNotEmpty || hasWebTargets();
    exceptionInputController = TextEditingController();
    suspendPackage = draft.suspendPackage;
    lockoutRestOfDay = draft.lockoutRestOfDay;
    lychnikonRoutines = {...draft.lychnikonRoutines};
    lychnikonPenaltyEnabled = draft.lychnikonPenaltyEnabled;
    lychnikonPenaltyDays = draft.lychnikonPenaltyDays.clamp(1, 14);
    lychnikonFailClosed = draft.lychnikonFailClosed;
    healthCalorieChecks = [...draft.healthCalorieChecks];
    healthMaxDaysSinceWorkout = draft.healthMaxDaysSinceWorkout;
    healthFailClosed = draft.healthFailClosed;
    wearableWindowMinutes = draft.wearableWindowMinutes;
    wearableMinBpm = draft.wearableMinBpm;
    wearableFailClosed = draft.wearableFailClosed;
    drivingWarnHoldS = draft.drivingWarnHoldS;
    drivingPunishHoldS = draft.drivingPunishHoldS;
    drivingUseCap = draft.drivingUseCap;
    drivingUseLimit = draft.drivingUseLimit;
    drivingFailClosed = draft.drivingFailClosed;
    calendarGapMinutes = draft.calendarGapMinutes;
    calendarUnloggedMinutes = draft.calendarUnloggedMinutes;
    calendarFailClosed = draft.calendarFailClosed;
    locationPlaceIds = {...draft.locationPlaceIds};
    locationMode = draft.locationMode;
    locationDwellMinutes = draft.locationDwellMinutes.clamp(5, 180);
    locationFailClosed = draft.locationFailClosed;
    networkIds = {...draft.networkIds};
    networkIncludeUnknownWifi = draft.networkIncludeUnknownWifi;
    networkIncludeOffline = draft.networkIncludeOffline;
    networkMode = draft.networkMode;
    networkFailClosed = draft.networkFailClosed;
    bluetoothDeviceIds = {...draft.bluetoothDeviceIds};
    bluetoothMode = draft.bluetoothMode;
    bluetoothFailClosed = draft.bluetoothFailClosed;
    quotaMetric = draft.quotaMetric;
    quotaWindow = draft.quotaWindow;
    quotaRollingMinutes = draft.quotaRollingMinutes.clamp(15, 360);
    quotaDirection = draft.quotaDirection;
    quotaPool = draft.quotaPool;
    quotaCountMedia = draft.quotaCountMedia;
    goalTargets = [...draft.goalTargets];
    for (final field in _screen.packFields) {
      final match = draft.targets.where(
        (target) =>
            target.extensionId == field.extensionId &&
            target.kind == field.kind,
      );
      final key = match.isEmpty ? '' : match.first.package;
      if (field.choices.isEmpty) {
        packText[field.id] = TextEditingController(text: key);
      } else {
        packKey[field.id] = key;
      }
    }
    final lines = _screen.nestedGate?.lines ?? const <NestedGateLine>[];
    lineOrder = [
      for (var i = 0; i < lines.length; i++)
        if (lines[i].depth == 0) i,
    ];
    for (final i in lineOrder) {
      if (lines[i].quotaLimit) selectedLine = i;
    }
    final storedSummary = draft.summary.trim();
    final hasCustom =
        _screen.heldAction == null &&
        _screen.whenEditable &&
        storedSummary.isNotEmpty &&
        storedSummary != autoSummary;
    customDescription = hasCustom;
    descriptionController = TextEditingController(
      text: hasCustom ? storedSummary : '',
    );
  }

  int get advancedCount {
    var count = 0;
    if (keywords.isNotEmpty) count++;
    if (_hasVisionDetailsBeyondCategories) count++;
    if (domainAllowlistMode || domainExceptions.isNotEmpty) count++;
    if (locationPlaceIds.isNotEmpty ||
        networkIds.isNotEmpty ||
        networkIncludeUnknownWifi ||
        networkIncludeOffline ||
        bluetoothDeviceIds.isNotEmpty) {
      count++;
    }
    if (signals.isNotEmpty) count++;
    if (lychnikonRoutines.isNotEmpty ||
        lychnikonPenaltyEnabled ||
        lychnikonFailClosed) {
      count++;
    }
    if (healthCalorieChecks.isNotEmpty ||
        healthMaxDaysSinceWorkout != null ||
        healthFailClosed) {
      count++;
    }
    if (wearableMinBpm != null || wearableFailClosed) count++;
    if (drivingWarnHoldS != null ||
        drivingPunishHoldS != null ||
        drivingFailClosed) {
      count++;
    }
    if (calendarGapMinutes != null ||
        calendarUnloggedMinutes != null ||
        calendarFailClosed) {
      count++;
    }
    if (!_screen.whenEditable ||
        _screen.nestedGate != null ||
        additions.isNotEmpty ||
        quotaCopy ||
        reordered ||
        childRemoved ||
        wrapNotAt >= 0) {
      count++;
    }
    if (laterAction.isNotEmpty) count++;
    if (suspendPackage) count++;
    if (lockoutRestOfDay) count++;
    if (stopMedia || abandonAudioFocus) count++;
    if (pause) count++;
    if (buddy) count++;
    if (profileId.isNotEmpty) count++;
    return count;
  }

  bool get advancedInUse => advancedCount > 0;

  bool get _hasVisionDetailsBeyondCategories {
    if (_parseApps(whitelistTextController.text).isNotEmpty ||
        _parseApps(blacklistTextController.text).isNotEmpty) {
      return true;
    }
    if (!screenWatch) return false;
    if (sampleSeconds != 5) return true;
    if (fiveController.text.trim().isNotEmpty) return true;
    final falconsText = falconsController.text.trim();
    final defaultAdult = catalogAdultCutoff(_screen.viceCategories);
    if (falconsText.isNotEmpty) {
      final parsed = double.tryParse(falconsText);
      if (defaultAdult == null || parsed != defaultAdult) return true;
    }
    final viceText = viceCutoffController.text.trim();
    if (viceText.isNotEmpty) {
      final parsed = double.tryParse(viceText);
      final expectedVice = _expectedViceCutoff();
      if (expectedVice == null || parsed != expectedVice) return true;
    }
    return false;
  }

  double? _expectedViceCutoff() {
    final fromSelected = <double>[
      for (final cat in _screen.viceCategories)
        if (!cat.isAdult && visionCategories.contains(cat.id))
          cat.defaultCutoff,
    ];
    if (fromSelected.isNotEmpty) {
      return fromSelected.reduce((a, b) => a < b ? a : b);
    }
    return catalogViceCutoff(_screen.viceCategories);
  }

  bool _appPick(RuleTarget target, Set<String> shownPackFields) {
    if (shownPackFields.contains('${target.extensionId}/${target.kind}')) {
      return false;
    }
    final id = target.extensionId;
    if (id.isEmpty ||
        id == 'lockin.builtin.apps' ||
        id == 'lockin.builtin.web') {
      return true;
    }
    final isSocialPack = _screen.socialPacks.any((p) => p.extensionId == id);
    if (isSocialPack && socialEntityKinds.contains(target.kind)) {
      return true;
    }
    return target.kind == 'app_list' ||
        target.kind == 'host' ||
        target.kind == 'surface' ||
        target.kind == 'list';
  }

  String savedKey(PackField field) {
    if (field.choices.isEmpty) {
      return packText[field.id]?.text.trim() ?? '';
    }
    return packKey[field.id] ?? '';
  }

  int _savedIntervalMs(RuleDraft base) {
    if (_screen.visionPrecision == null || !screenWatch) {
      return base.sampleIntervalMs;
    }
    return sampleSeconds * 1000;
  }

  double? _savedLine(TextEditingController controller, double? kept) {
    if (_screen.visionPrecision == null || !screenWatch) return kept;
    if (_screen.viceCategories.isEmpty) return kept;
    return double.tryParse(controller.text.trim()) ?? kept;
  }

  List<String> _parseApps(String text) {
    return text
        .split(RegExp(r'[,;\s]+'))
        .map((s) => s.trim())
        .where((s) => s.isNotEmpty)
        .toList();
  }

  String? _viceCutoffRefusal(String text) {
    if (visionCategories.every((id) => id == 'adult')) return null;
    return adultLineRefusal(text, 'vice cutoff');
  }

  bool _validateVisionLines() {
    if (_screen.visionPrecision != null &&
        screenWatch &&
        _screen.viceCategories.isNotEmpty) {
      final refusal =
          adultLineRefusal(falconsController.text, 'Falcons') ??
          adultLineRefusal(fiveController.text, 'five-class') ??
          _viceCutoffRefusal(viceCutoffController.text);
      if (refusal != null) {
        intervalRefusal = refusal;
        notifyChanged();
        return false;
      }
    }
    return true;
  }
}
