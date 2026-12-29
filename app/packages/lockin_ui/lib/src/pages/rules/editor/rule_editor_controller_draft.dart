part of 'rule_editor_controller.dart';

extension RuleEditorControllerDraft on RuleEditorController {
  String _outcome(RuleActionChoice choice) {
    if (choice.id != 'redirect') return choice.outcome;
    final name = redirectName.isNotEmpty
        ? redirectName
        : _screen.draft.redirectName;
    return name.isEmpty ? 'redirected' : 'redirected to $name';
  }

  List<SocialAppPackOption> get activeSocialPacks {
    final activeIds = <String>{
      for (final t in targets) t.extensionId,
      for (final e in socialAppExceptions) e.extensionId,
    };
    return [
      for (final pack in _screen.socialPacks)
        if (activeIds.contains(pack.extensionId)) pack,
    ];
  }

  SocialAppPackOption? get primaryRedirectPack {
    if (redirectExtensionId.isNotEmpty) {
      for (final pack in _screen.socialPacks) {
        if (pack.extensionId == redirectExtensionId && pack.supportsRedirect) {
          return pack;
        }
      }
    }
    for (final pack in activeSocialPacks) {
      if (pack.supportsRedirect) return pack;
    }
    return null;
  }

  bool get canHideSurface {
    if (activeSocialPacks.any((p) => p.supportsHide)) return true;
    if (_screen.hideKinds.isEmpty) return false;
    return targets.any((t) => _screen.hideKinds.contains(t.kind));
  }

  bool get canRedirect =>
      activeSocialPacks.any((p) => p.supportsRedirect) ||
      redirectSurfaceKey.isNotEmpty;

  List<RuleActionChoice> get availableActions => [
    for (final choice in ruleActions)
      if (choice.available ||
          (choice.id == 'hide' && canHideSurface) ||
          (choice.id == 'redirect' && canRedirect))
        choice,
  ];

  List<RuleActionChoice> get unavailableActions => [
    for (final choice in ruleActions)
      if (!choice.available &&
          !(choice.id == 'hide' && canHideSurface) &&
          !(choice.id == 'redirect' && canRedirect))
        choice,
  ];

  void toggleSocialTarget({
    required String extensionId,
    required String kind,
    required String key,
    required String label,
    String appName = '',
  }) {
    final exists = targets.any(
      (t) => t.extensionId == extensionId && t.kind == kind && t.package == key,
    );
    setSocialTarget(
      extensionId: extensionId,
      kind: kind,
      key: key,
      label: label,
      enabled: !exists,
    );
  }

  void setSocialTarget({
    required String extensionId,
    required String kind,
    required String key,
    required String label,
    required bool enabled,
  }) {
    targets.removeWhere(
      (t) => t.extensionId == extensionId && t.kind == kind && t.package == key,
    );
    if (enabled) {
      targets.add(
        RuleTarget(
          name: label,
          package: key,
          detail: key,
          kind: kind,
          extensionId: extensionId,
        ),
      );
    }
    notifyChanged();
  }

  void setSocialException({
    required String extensionId,
    required String kind,
    required String key,
    required String label,
    required bool enabled,
  }) {
    socialAppExceptions.removeWhere(
      (e) => e.extensionId == extensionId && e.kind == kind && e.package == key,
    );
    if (enabled) {
      socialAppExceptions = [
        ...socialAppExceptions,
        RuleTarget(
          name: label,
          package: key,
          detail: key,
          kind: kind,
          extensionId: extensionId,
        ),
      ];
    }
    notifyChanged();
  }

  void addSocialEntity({
    required String extensionId,
    required String kind,
    required String key,
    required String label,
    required bool asException,
  }) {
    final cleaned = key.trim();
    if (cleaned.isEmpty) return;
    final lower = cleaned.toLowerCase();
    final list = asException ? socialAppExceptions : targets;
    final duplicate = list.any(
      (t) =>
          t.extensionId == extensionId &&
          t.kind == kind &&
          t.package.toLowerCase() == lower,
    );
    if (duplicate) return;
    final entry = RuleTarget(
      name: label.isEmpty ? cleaned : label,
      package: cleaned,
      detail: cleaned,
      kind: kind,
      extensionId: extensionId,
    );
    if (asException) {
      socialAppExceptions = [...socialAppExceptions, entry];
    } else {
      targets.add(entry);
    }
    notifyChanged();
  }

  void removeSocialEntity(RuleTarget target) {
    final lower = target.package.toLowerCase();
    socialAppExceptions = [
      for (final item in socialAppExceptions)
        if (!(item.extensionId == target.extensionId &&
            item.kind == target.kind &&
            item.package.toLowerCase() == lower))
          item,
    ];
    targets.removeWhere(
      (item) =>
          item.extensionId == target.extensionId &&
          item.kind == target.kind &&
          item.package.toLowerCase() == lower,
    );
    notifyChanged();
  }

  void setSocialRedirect({
    required String extensionId,
    required String surfaceKey,
    required String label,
  }) {
    redirectExtensionId = extensionId;
    redirectSurfaceKey = surfaceKey;
    redirectName = label;
    notifyChanged();
  }

  String get actionId {
    for (final choice in availableActions) {
      if (choice.id == action) return choice.id;
    }
    return 'launch';
  }

  String get profileLine {
    final name = _screen.profiles[profileId];
    if (name != null) return 'Runs only while $name is on';
    return _screen.draft.profileLine;
  }

  List<String> _summaryTargetNames() => [
    for (final target in targets) target.name,
    for (final field in _screen.packFields)
      if (savedKey(field).isNotEmpty) _packChoiceLabel(field, savedKey(field)),
  ];

  String _packChoiceLabel(PackField field, String key) {
    for (final choice in field.choices) {
      if (choice.key == key) return choice.label;
    }
    return field.title;
  }

  static const _dayNames = ['Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat', 'Sun'];

  String get defaultName {
    final names = _summaryTargetNames();
    if (names.length == 1) return names.first;
    if (names.length == 2) return '${names[0]} & ${names[1]}';
    if (names.length > 2) {
      return '${names[0]}, ${names[1]} +${names.length - 2}';
    }
    if (domainAllowlistMode) return 'Web Allowlist';
    if (_screen.visionPrecision != null && screenWatch) return 'Screen Content';
    if (keywords.isNotEmpty) return 'Keyword Filter';
    return 'Untitled rule';
  }

  String _daysPhrase(Set<int> selected) {
    if (selected.isEmpty || selected.length >= 7) return '';
    if (selected.length == 5 &&
        const [0, 1, 2, 3, 4].every(selected.contains)) {
      return ' on weekdays';
    }
    if (selected.length == 2 && selected.contains(5) && selected.contains(6)) {
      return ' on weekends';
    }
    final sorted = selected.toList()..sort();
    final labels = [
      for (final d in sorted)
        if (d >= 0 && d < _dayNames.length) _dayNames[d],
    ];
    return labels.isEmpty ? '' : ' on ${labels.join(', ')}';
  }

  String _actionPhrase(RuleActionChoice chosen) {
    var text = _outcome(chosen);
    if (actionId == 'launch' || actionId == 'close') {
      if (lockoutRestOfDay) {
        text = '$text for the rest of the day';
      } else if (lockoutMinutes > 0) {
        text = '$text for ${lockoutMinutes}m';
      }
    }
    if (laterAction.isNotEmpty && laterAction != actionId) {
      final laterChoice = ruleActions.firstWhere(
        (item) => item.id == laterAction,
        orElse: () => chosen,
      );
      final tries = laterAfter == 1 ? 'try' : 'tries';
      text =
          '$text, then ${laterChoice.title.toLowerCase()} after $laterAfter $tries';
    }
    return text;
  }

  String _quotaPhrase() {
    final isGoal = quotaDirection == QuotaDirection.QUOTA_DIRECTION_NOT_REACHED;
    final isOpens = quotaMetric == QuotaMetric.QUOTA_METRIC_OPENS;
    if (isGoal) {
      final goalNames = goalTargets
          .map((t) => t.name)
          .where((n) => n.isNotEmpty)
          .toList();
      final goalLabel = goalNames.isEmpty ? 'a goal app' : goalNames.join(', ');
      final unit = isOpens ? (limitMinutes == 1 ? 'open' : 'opens') : 'min';
      return ' until $limitMinutes $unit in $goalLabel';
    }
    final unit = isOpens ? (limitMinutes == 1 ? 'open' : 'opens') : 'minutes';
    final windowText = switch (quotaWindow) {
      QuotaWindow.QUOTA_WINDOW_HOUR => ' an hour',
      QuotaWindow.QUOTA_WINDOW_ROLLING =>
        ' in a ${quotaRollingMinutes.clamp(15, 360)}m rolling window',
      _ => ' a day',
    };
    return ' after $limitMinutes $unit$windowText';
  }

  List<String> _conditionQualifiers({required bool includeVisionAndKeywords}) {
    final items = <String>[
      for (final clause in signals)
        if (clause.line.isNotEmpty) clause.line,
    ];
    if (includeVisionAndKeywords) {
      if (_screen.visionPrecision != null &&
          screenWatch &&
          visionCategories.isNotEmpty) {
        final cats = visionCategories.toList()..sort();
        items.add('screen detects ${cats.join(', ')}');
      }
      if (keywords.isNotEmpty) {
        final preview = keywords.take(2).map((k) => '"$k"').join(', ');
        final more = keywords.length > 2 ? ' +${keywords.length - 2}' : '';
        items.add('keywords $preview$more');
      }
    }
    if (lychnikonRoutines.isNotEmpty) {
      items.add('Lychnikon (${lychnikonRoutines.join(', ')})');
    }
    if (healthCalorieChecks.isNotEmpty || healthMaxDaysSinceWorkout != null) {
      items.add('Health Connect goal unmet');
    }
    if (wearableMinBpm != null) {
      items.add('heart rate under $wearableMinBpm');
    }
    if (drivingWarnHoldS != null || drivingPunishHoldS != null) {
      items.add('driving guard active');
    }
    if (calendarGapMinutes != null || calendarUnloggedMinutes != null) {
      items.add('calendar condition');
    }
    if (locationPlaceIds.isNotEmpty) {
      final n = locationPlaceIds.length;
      items.add('$n ${n == 1 ? 'location' : 'locations'}');
    }
    if (networkIds.isNotEmpty ||
        networkIncludeUnknownWifi ||
        networkIncludeOffline) {
      items.add('network condition');
    }
    if (bluetoothDeviceIds.isNotEmpty) {
      final n = bluetoothDeviceIds.length;
      items.add('$n Bluetooth ${n == 1 ? 'device' : 'devices'}');
    }
    return items;
  }

  String get autoSummary {
    final chosen = ruleActions.firstWhere(
      (item) => item.id == actionId,
      orElse: () => ruleActions.first,
    );
    final outcomeText = _actionPhrase(chosen);
    final whenText = switch (when) {
      0 => '',
      1 =>
        ' from ${minuteLabel(startMinute)} to ${minuteLabel(endMinute)}${_daysPhrase(days)}',
      2 => _quotaPhrase(),
      _ => ' for ${restMinutes}m after ${useMinutes}m of use',
    };
    final names = _summaryTargetNames();
    final qualifiers = _conditionQualifiers(
      includeVisionAndKeywords: names.isNotEmpty || domainAllowlistMode,
    );
    final qualifierText = qualifiers.isEmpty
        ? ''
        : ' while ${qualifiers.join(' and ')}';

    if (everythingMode) {
      final left = appExclusions.take(3).map((item) => item.name).join(', ');
      final more = appExclusions.length > 3
          ? ' +${appExclusions.length - 3}'
          : '';
      final except = left.isEmpty ? '' : ' except $left$more';
      if (keywords.isNotEmpty) {
        final preview = keywords.take(2).map((k) => '"$k"').join(', ');
        final extra = keywords.length > 2 ? ' +${keywords.length - 2}' : '';
        return 'Screens matching $preview$extra in every app$except are $outcomeText$whenText$qualifierText.';
      }
      return 'Every app$except is $outcomeText$whenText$qualifierText.';
    }
    if (names.isEmpty) {
      if (domainAllowlistMode) {
        final allowed = domainExceptions.map((e) => e.name).toList();
        final base = allowed.isEmpty
            ? 'All websites are $outcomeText'
            : 'All websites except ${allowed.join(', ')} are $outcomeText';
        return '$base$whenText$qualifierText.';
      }
      if (_screen.visionPrecision != null && screenWatch) {
        final cats = visionCategories.toList()..sort();
        final target = cats.isEmpty
            ? 'Screen content'
            : 'Screen (${cats.join(', ')})';
        return '$target is $outcomeText$whenText$qualifierText.';
      }
      if (keywords.isNotEmpty) {
        final preview = keywords.take(2).map((k) => '"$k"').join(', ');
        final more = keywords.length > 2 ? ' +${keywords.length - 2}' : '';
        return 'Screens matching $preview$more are $outcomeText$whenText$qualifierText.';
      }
      return 'Pick an app for this rule.';
    }
    final subject = names.length == 1
        ? '${names.first} is'
        : '${names.sublist(0, names.length - 1).join(', ')} and ${names.last} are';
    final exceptionText = socialAppExceptions.isEmpty
        ? ''
        : ' (except ${socialAppExceptions.take(3).map((e) => e.name).join(', ')}${socialAppExceptions.length > 3 ? ' +${socialAppExceptions.length - 3}' : ''})';
    return '$subject $outcomeText$whenText$qualifierText$exceptionText.';
  }

  String get summary {
    if (_screen.heldAction != null || !_screen.whenEditable) {
      return _screen.draft.summary;
    }
    if (customDescription) {
      final text = descriptionController.text.trim();
      if (text.isNotEmpty) return text;
    }
    return autoSummary;
  }

  String targetLabel(RuleTarget target) => switch (target.kind) {
    'host' => '1 domain',
    'surface' => '1 part',
    'app_list' => '1 app list',
    'list' => '1 list',
    _ => '1 app',
  };

  bool hasWebTargets() {
    final socialIds = {for (final p in _screen.socialPacks) p.extensionId};
    for (final target in [...targets, ...extra]) {
      if (target.kind == 'host' || target.kind == 'list') {
        return true;
      }
      if (target.kind == 'surface' && !socialIds.contains(target.extensionId)) {
        return true;
      }
    }
    return _screen.packFields.any(
      (field) => field.kind == 'list' && savedKey(field).isNotEmpty,
    );
  }

  void addDomainException() {
    final raw = exceptionInputController.text.trim();
    if (raw.isEmpty) return;
    if (domainExceptions.any((e) => e.id == raw || e.package == raw)) {
      exceptionInputController.clear();
      return;
    }
    domainExceptions = [
      ...domainExceptions,
      RuleTarget(
        name: raw,
        package: raw,
        detail: raw,
        kind: 'host',
        extensionId: 'lockin.builtin.web',
        icon: Icons.language_outlined,
      ),
    ];
    exceptionInputController.clear();
    notifyChanged();
  }

  RuleDraft get draft {
    final base = _screen.draft;
    return RuleDraft(
      id: _ruleId,
      title: titleController.text.trim(),
      targets: [
        ...targets,
        ...extra,
        for (final field in _screen.packFields)
          if (savedKey(field).isNotEmpty)
            RuleTarget(
              name: field.title,
              package: savedKey(field),
              detail: savedKey(field),
              kind: field.kind,
              extensionId: field.extensionId,
            ),
      ],
      when: when,
      days: {...days},
      action: _screen.heldAction != null ? base.action : actionId,
      pause: pause,
      buddy: buddy,
      enabled: base.enabled,
      startMinute: startMinute,
      endMinute: endMinute,
      limitMinutes: limitMinutes,
      duplicateQuota: quotaCopy,
      childOrder: reordered ? [...lineOrder] : const [],
      removedChild: childRemoved ? removedStored : -1,
      additions: additions,
      wrapNotAt: wrapNotAt,
      pauseSeconds: pauseSeconds,
      summary: summary,
      tags: base.tags,
      profileId: profileId,
      redirectName: redirectName,
      redirectSurfaceKey: redirectSurfaceKey,
      redirectExtensionId: redirectExtensionId,
      socialAppExceptions: [...socialAppExceptions],
      intention: intentionController.text.trim(),
      lockoutMinutes: lockoutMinutes,
      stopMedia: stopMedia,
      abandonAudioFocus: abandonAudioFocus,
      laterAction: laterAction,
      laterAfter: laterAfter,
      useMinutes: useMinutes,
      restMinutes: restMinutes,
      sampleIntervalMs: _savedIntervalMs(base),
      precision: base.precision,
      screenWatch: _screen.visionPrecision == null
          ? base.screenWatch
          : screenWatch,
      settleMs: base.settleMs,
      scrollSampleMs: base.scrollSampleMs,
      skipHashDistance: base.skipHashDistance,
      ocrMargin: base.ocrMargin,
      falconsLine: _savedLine(falconsController, base.falconsLine),
      fiveClassLine: _savedLine(fiveController, base.fiveClassLine),
      visionCategories: {...visionCategories},
      viceCutoff: _savedLine(viceCutoffController, base.viceCutoff),
      visionAppWhitelist: _parseApps(whitelistTextController.text),
      visionAppBlacklist: _parseApps(blacklistTextController.text),
      keywords: [...keywords],
      keywordScanScope: everythingMode
          ? KeywordScanScope.KEYWORD_SCAN_SCOPE_ALL_EXCEPT_EXEMPT
          : keywordScanScope,
      keywordScanApps: [...keywordScanApps],
      keywordExemptApps: [
        ...keywordExemptApps,
        if (everythingMode)
          for (final app in appExclusions)
            if (app.package.isNotEmpty &&
                !keywordExemptApps.contains(app.package))
              app.package,
      ],
      domainExceptions: [...domainExceptions],
      domainAllowlistMode: domainAllowlistMode,
      everythingMode: everythingMode,
      appExclusions: [...appExclusions],
      blockAtDns: blockAtDns,
      suspendPackage: suspendPackage,
      lockoutRestOfDay: lockoutRestOfDay,
      lychnikonRoutines: {...lychnikonRoutines},
      lychnikonPenaltyEnabled: lychnikonPenaltyEnabled,
      lychnikonPenaltyDays: lychnikonPenaltyDays,
      lychnikonFailClosed: lychnikonFailClosed,
      healthCalorieChecks: [...healthCalorieChecks],
      healthMaxDaysSinceWorkout: healthMaxDaysSinceWorkout,
      healthFailClosed: healthFailClosed,
      wearableWindowMinutes: wearableWindowMinutes,
      wearableMinBpm: wearableMinBpm,
      wearableFailClosed: wearableFailClosed,
      drivingWarnHoldS: drivingWarnHoldS,
      drivingPunishHoldS: drivingPunishHoldS,
      drivingUseCap: drivingUseCap,
      drivingUseLimit: drivingUseLimit,
      drivingFailClosed: drivingFailClosed,
      calendarGapMinutes: calendarGapMinutes,
      calendarUnloggedMinutes: calendarUnloggedMinutes,
      calendarFailClosed: calendarFailClosed,
      locationPlaceIds: {...locationPlaceIds},
      locationMode: locationMode,
      locationDwellMinutes: locationDwellMinutes,
      locationFailClosed: locationFailClosed,
      networkIds: {...networkIds},
      networkIncludeUnknownWifi: networkIncludeUnknownWifi,
      networkIncludeOffline: networkIncludeOffline,
      networkMode: networkMode,
      networkFailClosed: networkFailClosed,
      bluetoothDeviceIds: {...bluetoothDeviceIds},
      bluetoothMode: bluetoothMode,
      bluetoothFailClosed: bluetoothFailClosed,
      quotaMetric: quotaMetric,
      quotaWindow: quotaWindow,
      quotaRollingMinutes: quotaRollingMinutes,
      quotaDirection: quotaDirection,
      quotaPool: quotaPool,
      quotaCountMedia: quotaCountMedia,
      goalTargets: [...goalTargets],
      signals: signals,
    );
  }
}
