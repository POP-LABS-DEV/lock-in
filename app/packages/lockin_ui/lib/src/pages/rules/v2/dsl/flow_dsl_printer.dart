import '../models/basic_rule_model.dart';
import '../models/rule_flow_graph.dart';
import '../models/rule_flow_node.dart';

/// Formats a [RuleFlowGraph] into canonical, human-readable Lock-In Flow DSL (`.lfl`).
String formatFlowDsl(RuleFlowGraph graph) {
  final out = StringBuffer();
  final title = graph.title.trim().isEmpty
      ? 'Untitled Flow'
      : graph.title.trim();
  out.writeln('flow ${_quote(title)} {');
  if (graph.id.isNotEmpty) {
    out.writeln('  id ${_quote(graph.id)}');
  }
  out.writeln('  enabled ${graph.enabled}');
  if (graph.profileId.isNotEmpty) {
    out.writeln('  profile ${_quote(graph.profileId)}');
  }
  if (graph.deviceScopeMode == 'platforms' && graph.deviceScopeIds.isNotEmpty) {
    out.writeln('  devices platforms [${graph.deviceScopeIds.join(', ')}]');
  } else if (graph.deviceScopeMode == 'devices' &&
      graph.deviceScopeIds.isNotEmpty) {
    out.writeln(
      '  devices ids [${graph.deviceScopeIds.map(_quote).join(', ')}]',
    );
  }
  if (graph.exceptions.isNotEmpty) {
    out.writeln('  except [${graph.exceptions.map(_fmtTarget).join(', ')}]');
  }
  if (graph.domainAllowlistMode) {
    out.writeln('  domain_allowlist true');
  }
  if (!graph.blockAtDns) {
    out.writeln('  dns_block false');
  }
  if (graph.missingInputPolicy != 'unspecified') {
    final pol = switch (graph.missingInputPolicy) {
      'hold' => 'hold',
      'skip' => 'skip',
      'lastTrusted' => 'last_trusted',
      _ => graph.missingInputPolicy,
    };
    if (graph.missingInputMaxAgeMs > 0) {
      out.writeln(
        '  missing_input $pol(max_age: ${graph.missingInputMaxAgeMs}ms)',
      );
    } else {
      out.writeln('  missing_input $pol');
    }
  }
  if (graph.notifyBuddy) {
    out.writeln('  notify_buddy true');
  }
  if (graph.explanationHeadline.isNotEmpty ||
      graph.explanationDetail.isNotEmpty ||
      graph.explanationNext.isNotEmpty) {
    out.writeln('  explanation {');
    if (graph.explanationHeadline.isNotEmpty) {
      out.writeln('    headline ${_quote(graph.explanationHeadline)}');
    }
    if (graph.explanationDetail.isNotEmpty) {
      out.writeln('    detail ${_quote(graph.explanationDetail)}');
    }
    if (graph.explanationNext.isNotEmpty) {
      out.writeln('    next ${_quote(graph.explanationNext)}');
    }
    out.writeln('  }');
  }

  // Detect block
  final detects = graph.nodes
      .where((n) => n.category == FlowNodeCategory.detect)
      .toList();
  if (detects.isNotEmpty) {
    final detectLines = <String>[];
    for (final node in detects) {
      switch (node.kind) {
        case FlowNodeKind.appOrSite:
          if (node.params['everythingMode'] == true) {
            detectLines.add('    every_app');
          } else {
            final items = targetMetaFromParams(
              node.params,
              fallbackLabels: node.targets,
            );
            if (items.isNotEmpty) {
              detectLines.add('    apps [${items.map(_fmtTarget).join(', ')}]');
            }
          }
        case FlowNodeKind.usageQuota:
          detectLines.add('    ${_fmtDetectQuota(node)}');
        case FlowNodeKind.screenVision:
          final cats =
              (node.params['categories'] as List?)?.cast<String>() ??
              const ['adult'];
          final opts = <String>[];
          final sample = (node.params['sampleIntervalMs'] as int?) ?? 0;
          if (sample > 0) opts.add('sample: ${_fmtMs(sample)}');
          final settle = (node.params['settleMs'] as int?) ?? 200;
          if (settle > 0 && settle != 200) opts.add('settle: ${settle}ms');
          final marqo = (node.params['falconsLine'] as num?)?.toDouble();
          if (marqo != null) opts.add('marqo: ${marqo.toStringAsFixed(2)}');
          final freepik = (node.params['fiveClassLine'] as num?)?.toDouble();
          if (freepik != null) {
            opts.add('freepik: ${freepik.toStringAsFixed(2)}');
          }
          final catList = cats.map(_quote).join(', ');
          detectLines.add(
            opts.isEmpty
                ? '    vision categories [$catList]'
                : '    vision categories [$catList] (${opts.join(', ')})',
          );
        case FlowNodeKind.keywords:
          final words =
              (node.params['keywords'] as List?)?.cast<String>() ?? const [];
          if (words.isNotEmpty || node.smartFilter) {
            final opts = <String>[];
            if (node.params['scanScope'] == 'onlyListed') {
              opts.add('scope: only_listed');
            } else if (node.params['scanScope'] == 'browsersOnly') {
              opts.add('scope: browsers_only');
            }
            final scan =
                (node.params['scanPackages'] as List?)?.cast<String>() ??
                const [];
            if (scan.isNotEmpty) {
              opts.add('scan: [${scan.map(_quote).join(', ')}]');
            }
            final exempt =
                (node.params['exemptPackages'] as List?)?.cast<String>() ??
                const [];
            if (exempt.isNotEmpty) {
              opts.add('exempt: [${exempt.map(_quote).join(', ')}]');
            }
            if (node.smartFilter) opts.add('browser: smart_filter');
            final wordList = words.map(_quote).join(', ');
            detectLines.add(
              opts.isEmpty
                  ? '    keywords [$wordList]'
                  : '    keywords [$wordList] (${opts.join(', ')})',
            );
          }
        default:
          break;
      }
    }
    if (detectLines.isNotEmpty) {
      out.writeln();
      out.writeln('  detect {');
      for (final l in detectLines) {
        out.writeln(l);
      }
      out.writeln('  }');
    }
  }

  // Punishments & upstream condition expressions
  final punishes = graph.nodes
      .where((n) => n.category == FlowNodeCategory.punish)
      .toList();
  final branchExprs = <String, String?>{};
  for (final p in punishes) {
    branchExprs[p.id] = _exprUpstreamOf(graph, p.id, FlowEdgeKind.trigger);
  }

  String? sharedWhen;
  var emitPerBranchWhen = false;
  if (punishes.length == 1) {
    sharedWhen = branchExprs[punishes.single.id];
  } else if (punishes.length > 1) {
    final first = branchExprs[punishes.first.id];
    if (first != null && punishes.every((p) => branchExprs[p.id] == first)) {
      sharedWhen = first;
    } else {
      emitPerBranchWhen = true;
    }
  } else {
    // No punish nodes: format loose condition nodes.
    final loose = <String>[];
    for (final n in graph.nodes) {
      if (n.category == FlowNodeCategory.condition) {
        final s = _fmtConditionNode(n);
        if (s != null) loose.add(s);
      }
    }
    if (loose.isNotEmpty) sharedWhen = loose.join('\n    and ');
  }

  if (sharedWhen != null && sharedWhen.isNotEmpty) {
    out.writeln();
    out.writeln('  when {');
    out.writeln('    $sharedWhen');
    out.writeln('  }');
  }

  for (final p in punishes) {
    out.writeln();
    _writeBranch(
      out,
      graph,
      p,
      localWhen: emitPerBranchWhen ? branchExprs[p.id] : null,
    );
  }

  out.writeln('}');
  return out.toString();
}

void _writeBranch(
  StringBuffer out,
  RuleFlowGraph graph,
  FlowNode p, {
  String? localWhen,
}) {
  if (p.title.trim().isNotEmpty) {
    out.writeln('  then ${_quote(p.title.trim())} {');
  } else {
    out.writeln('  then {');
  }
  if (localWhen != null && localWhen.isNotEmpty) {
    out.writeln('    when $localWhen');
  }
  final targetItems = targetMetaFromParams(p.params, fallbackLabels: p.targets);
  final targetStr = p.matchDetectedTargets || targetItems.isEmpty
      ? 'detected'
      : '[${targetItems.map(_fmtTarget).join(', ')}]';
  final durStr = _fmtDuration(p.duration);

  switch (p.kind) {
    case FlowNodeKind.blockScreen:
      out.writeln('    block $targetStr for $durStr');
    case FlowNodeKind.closeApp:
      out.writeln('    close $targetStr for $durStr');
    case FlowNodeKind.suspendApp:
      out.writeln('    suspend $targetStr for $durStr');
    case FlowNodeKind.stopMedia:
      if (p.abandonAudioFocus) {
        out.writeln(
          '    stop_media $targetStr (abandon_audio_focus: true) for $durStr',
        );
      } else {
        out.writeln('    stop_media $targetStr for $durStr');
      }
    case FlowNodeKind.hideSurface:
      out.writeln('    hide_surface $targetStr');
    case FlowNodeKind.redirect:
      final dest = p.redirectTarget;
      final destStr = dest == null
          ? 'app "com.example.app"'
          : _fmtTarget(
              BasicTargetItem(
                id: dest.id,
                label: dest.label,
                kind: dest.kind,
                extensionId: dest.extensionId,
              ),
            );
      out.writeln('    redirect to $destStr for $durStr');
    case FlowNodeKind.ringAlarm:
      final cfg = p.alarmConfig ?? const AlarmAudioConfig();
      final prot = cfg.isProtected ? ', protected: true' : '';
      out.writeln(
        '    alarm sound: ${_quote(cfg.toneId)}, volume: ${cfg.volumePercent}%, repeat: ${cfg.repeatIntervalMinutes}m$prot for $durStr',
      );
    case FlowNodeKind.mindfulPause:
      final sec = (p.params['pauseSeconds'] as int?) ?? 15;
      out.writeln('    pause ${sec}s for $durStr');
    case FlowNodeKind.whyPrompt:
      final minChars = (p.params['minChars'] as int?) ?? 15;
      out.writeln('    why_prompt min_chars: $minChars');
    case FlowNodeKind.timedDelay:
      final sec = (p.params['delaySeconds'] as int?) ?? 15;
      final leave = (p.params['leavePolicy'] as String?) == 'keep'
          ? 'keep'
          : 'restart';
      out.writeln('    delay ${sec}s (leave: $leave)');
    case FlowNodeKind.displayFilter:
      final gray = (p.params['grayscale'] as bool?) ?? true;
      final dim = (p.params['dimPercent'] as int?) ?? 0;
      final mute = (p.params['muteNotifications'] as bool?) ?? false;
      out.writeln(
        '    display_filter(grayscale: $gray, dim: $dim, mute_notifications: $mute)',
      );
    case FlowNodeKind.periodicPing:
      final mins = (p.params['pingIntervalMinutes'] as int?) ?? 5;
      final vib = (p.params['pingVibrate'] as bool?) ?? true;
      final snd = (p.params['pingSound'] as bool?) ?? false;
      out.writeln('    ping(every: ${mins}m, vibrate: $vib, sound: $snd)');
    case FlowNodeKind.notifyBuddy:
      if (!p.notifyBuddy && p.params['warnOnly'] == true) {
        out.writeln('    warn');
      } else {
        out.writeln('    notify_buddy');
      }
    default:
      out.writeln('    block $targetStr for $durStr');
  }

  if (p.kind != FlowNodeKind.stopMedia && p.stopMedia) {
    out.writeln('    stop_media true');
  }
  if (p.kind != FlowNodeKind.stopMedia && p.abandonAudioFocus) {
    out.writeln('    abandon_audio_focus true');
  }
  if (p.disableNotifications) {
    out.writeln('    disable_notifications true');
  }
  if (p.notifyBuddy && p.kind != FlowNodeKind.notifyBuddy) {
    out.writeln('    notify_buddy true');
  }
  if (p.intention.trim().isNotEmpty) {
    out.writeln('    instead ${_quote(p.intention.trim())}');
  }

  final clearExpr = _exprUpstreamOf(graph, p.id, FlowEdgeKind.clear);
  if (clearExpr != null && clearExpr.isNotEmpty) {
    out.writeln('    clear_when $clearExpr');
  } else if (p.params['clearGate'] is Map) {
    final cg = p.params['clearGate'] as Map;
    final ext = (cg['extensionId'] as String?) ?? '';
    final sig = (cg['signalId'] as String?) ?? '';
    if (ext.isNotEmpty && sig.isNotEmpty) {
      final op = (cg['op'] as String?) ?? 'eq';
      final val = cg['value'] ?? true;
      final fmtVal = val is String ? _quote(val) : '$val';
      out.writeln(
        '    clear_when signal(${_quote(ext)}, ${_quote(sig)}, op: $op, value: $fmtVal)',
      );
    }
  }

  final rawEsc = p.params['escalationSteps'];
  if (rawEsc is List && rawEsc.isNotEmpty) {
    out.writeln('    escalate {');
    for (final item in rawEsc) {
      if (item is! Map) continue;
      final att = (item['fromAttempt'] as int?) ?? 2;
      final rawAct = (item['action'] as String?) ?? 'block';
      final act = switch (rawAct) {
        'reflect' => 'pause',
        'whyPrompt' => 'why_prompt',
        _ => rawAct,
      };
      final lockMin = (item['lockoutMinutes'] as int?) ?? 0;
      if (lockMin > 0) {
        out.writeln('      attempt $att: $act ${_fmtMinutes(lockMin)}');
      } else {
        out.writeln('      attempt $att: $act');
      }
    }
    out.writeln('    }');
  }
  out.writeln('  }');
}

String? _exprUpstreamOf(
  RuleFlowGraph graph,
  String targetId,
  FlowEdgeKind edgeKind,
) {
  final visiting = <String>{};

  String? evalNode(String id, bool parens) {
    if (!visiting.add(id)) return null;
    final node = graph.nodeById(id);
    if (node == null) {
      visiting.remove(id);
      return null;
    }
    final incoming = graph.edges
        .where((e) => e.toId == id && e.kind == FlowEdgeKind.trigger)
        .map((e) => e.fromId)
        .toList();
    final ups = <String>[];
    for (final src in incoming) {
      final s = evalNode(src, true);
      if (s != null && s.isNotEmpty) ups.add(s);
    }
    visiting.remove(id);

    switch (node.kind) {
      case FlowNodeKind.logicAll:
        if (ups.isEmpty) return null;
        if (ups.length == 1) return ups.single;
        final joined = ups.join(' and ');
        return parens ? '($joined)' : joined;
      case FlowNodeKind.logicAny:
        if (ups.isEmpty) return null;
        if (ups.length == 1) return ups.single;
        final joined = ups.join(' or ');
        return parens ? '($joined)' : joined;
      case FlowNodeKind.logicNot:
        if (ups.isEmpty) return null;
        final inner = ups.length == 1 ? ups.single : '(${ups.join(' and ')})';
        return 'not $inner';
      default:
        // Only selector-level detect nodes are emitted in `detect { ... }`.
        final emittedInDetect =
            node.category == FlowNodeCategory.detect &&
            (node.kind == FlowNodeKind.appOrSite ||
                node.kind == FlowNodeKind.usageQuota ||
                node.kind == FlowNodeKind.screenVision ||
                node.kind == FlowNodeKind.keywords);
        if (emittedInDetect) {
          if (ups.isEmpty) return null;
          return ups.length == 1 ? ups.single : ups.join(' and ');
        }
        final own = _fmtConditionNode(node);
        if (own == null) {
          if (ups.isEmpty) return null;
          return ups.length == 1 ? ups.single : ups.join(' and ');
        }
        if (ups.isEmpty) return own;
        final joined = [...ups, own].join(' and ');
        return parens ? '($joined)' : joined;
    }
  }

  final direct = graph.edges
      .where((e) => e.toId == targetId && e.kind == edgeKind)
      .map((e) => e.fromId)
      .toList();
  final parts = <String>[];
  for (final src in direct) {
    final s = evalNode(src, direct.length > 1);
    if (s != null && s.isNotEmpty) parts.add(s);
  }
  if (parts.isEmpty) return null;
  if (parts.length == 1) return parts.single;
  return parts.join('\n    and ');
}

String? _fmtConditionNode(FlowNode node) {
  final p = node.params;
  switch (node.kind) {
    case FlowNodeKind.schedule:
      final rawWins = p['windows'];
      final windows = <Map<Object?, Object?>>[];
      if (rawWins is List && rawWins.isNotEmpty) {
        for (final w in rawWins) {
          if (w is Map) windows.add(w);
        }
      }
      if (windows.isEmpty) {
        windows.add({
          'startMinute': p['startMinute'] ?? 21 * 60,
          'endMinute': p['endMinute'] ?? 7 * 60,
          'days': p['days'] ?? const [0, 1, 2, 3, 4, 5, 6],
        });
      }
      final rendered = [
        for (final w in windows)
          'schedule(${_fmtClock((w['startMinute'] as int?) ?? 1260)}..${_fmtClock((w['endMinute'] as int?) ?? 420)}, days: ${_fmtDays((w['days'] as List?)?.cast<int>() ?? const [0, 1, 2, 3, 4, 5, 6])})',
      ];
      return rendered.length == 1
          ? rendered.single
          : '(${rendered.join(' or ')})';

    case FlowNodeKind.cooldown:
      final u = (p['useMinutes'] as int?) ?? 20;
      final r = (p['restMinutes'] as int?) ?? 10;
      return 'cooldown(use: ${_fmtMinutes(u)}, rest: ${_fmtMinutes(r)})';

    case FlowNodeKind.profile:
      final pid = (p['profileId'] as String?) ?? '';
      return pid.isEmpty ? null : 'profile(${_quote(pid)})';

    case FlowNodeKind.lychnikon:
      final routines =
          (p['routines'] as List?)?.cast<String>() ?? const ['morning'];
      final mode = (p['matchMode'] as String?) ?? 'incomplete';
      final days = (p['penaltyDays'] as int?) ?? 1;
      final fc = p['failClosed'] == true;
      final extra = <String>[
        'mode: $mode',
        if (mode != 'incomplete' && mode != 'done') 'penalty_days: $days',
        if (fc) 'fail_closed: true',
      ];
      return 'lychnikon([${routines.join(', ')}], ${extra.join(', ')})';

    case FlowNodeKind.contextPlace:
      final ids = (p['placeIds'] as List?)?.cast<String>() ?? const [];
      final mode = switch (p['locationMode']) {
        'outsideAll' => 'outside',
        'dwellGoal' => 'dwell(${(p['dwellMinutes'] as int?) ?? 30}m)',
        _ => 'inside',
      };
      final fc = p['locationFailClosed'] == true ? ', fail_closed: true' : '';
      return 'place([${ids.map(_quote).join(', ')}], mode: $mode$fc)';

    case FlowNodeKind.contextNetwork:
      final ids = (p['networkIds'] as List?)?.cast<String>() ?? const [];
      final mode = p['networkMode'] == 'notOnAny' ? 'not_on' : 'on';
      final extras = <String>[
        'mode: $mode',
        if (p['includeUnknownWifi'] == true) 'unknown_wifi: true',
        if (p['includeOffline'] == true) 'offline: true',
        if (p['networkFailClosed'] == true) 'fail_closed: true',
      ];
      return 'network([${ids.map(_quote).join(', ')}], ${extras.join(', ')})';

    case FlowNodeKind.contextBluetooth:
      final ids = (p['deviceIds'] as List?)?.cast<String>() ?? const [];
      final mode = p['bluetoothMode'] == 'connectedAny'
          ? 'connected'
          : 'disconnected';
      final fc = p['bluetoothFailClosed'] == false
          ? ', fail_closed: false'
          : '';
      return 'bluetooth([${ids.map(_quote).join(', ')}], mode: $mode$fc)';

    case FlowNodeKind.drivingSpeed:
      final args = <String>[
        'use_limit: ${(p['useLimit'] as bool?) ?? true}',
        'use_cap: ${(p['useCap'] as bool?) ?? true}',
        if (p['speedCapKmh'] is int) 'speed_cap: ${p['speedCapKmh']}',
        if (p['graceKmh'] is int) 'grace: ${p['graceKmh']}',
        'hold: ${(p['punishHoldS'] as int?) ?? 15}s',
        if (p['failClosed'] == true) 'fail_closed: true',
      ];
      return 'driving(${args.join(', ')})';

    case FlowNodeKind.downloadProtection:
      final args = <String>[
        'risky: ${(p['riskyPresent'] as bool?) ?? true}',
        'unreviewed_min: ${(p['unreviewedMin'] as int?) ?? 1}',
        if (((p['graceSeconds'] as int?) ?? 0) > 0)
          'grace: ${p['graceSeconds']}s',
        if (p['failClosed'] == true) 'fail_closed: true',
      ];
      return 'downloads(${args.join(', ')})';

    case FlowNodeKind.calendar:
      final args = <String>[
        if (p['gapMinutes'] is int)
          'gap: ${_fmtMinutes(p['gapMinutes'] as int)}',
        if (p['unloggedMinutes'] is int)
          'unlogged: ${_fmtMinutes(p['unloggedMinutes'] as int)}',
        if (p['failClosed'] == true) 'fail_closed: true',
      ];
      return 'calendar(${args.join(', ')})';

    case FlowNodeKind.healthConnect:
      final args = <String>[
        if (p['maxDaysSinceWorkout'] is int)
          'max_days_without_workout: ${p['maxDaysSinceWorkout']}',
        if (p['failClosed'] == true) 'fail_closed: true',
      ];
      return 'health(${args.join(', ')})';

    case FlowNodeKind.wearable:
      final args = <String>[
        if (p['minBpm'] is int) 'min_bpm: ${p['minBpm']}',
        'window: ${_fmtMinutes((p['windowMinutes'] as int?) ?? 60)}',
        if (p['failClosed'] == true) 'fail_closed: true',
      ];
      return 'wearable(${args.join(', ')})';

    case FlowNodeKind.repeatHits:
      final from = (p['fromAttempt'] as int?) ?? 2;
      final rst = switch (p['reset']) {
        'rolling' => 'rolling(${(p['resetMinutes'] as int?) ?? 60}m)',
        'never' => 'never',
        _ => 'day',
      };
      final scope = p['countScope'] == 'perTarget' ? 'per_target' : 'per_flow';
      return 'repeat_hits(from: $from, reset: $rst, scope: $scope)';

    case FlowNodeKind.extensionSignal:
      final ext = (p['extensionId'] as String?) ?? '';
      final sig = (p['signalId'] as String?) ?? '';
      if (ext.isEmpty || sig.isEmpty) return null;
      final key = (p['key'] as String?) ?? '';
      final op = (p['op'] as String?) ?? 'eq';
      final val = p['value'] ?? true;
      final fmtVal = val is String ? _quote(val) : '$val';
      final args = <String>[
        _quote(ext),
        _quote(sig),
        if (key.isNotEmpty) 'key: ${_quote(key)}',
        'op: $op',
        'value: $fmtVal',
        if (p['failClosed'] == true) 'fail_closed: true',
      ];
      return 'signal(${args.join(', ')})';

    default:
      return null;
  }
}

String _fmtDetectQuota(FlowNode node) {
  final p = node.params;
  final goal = p['direction'] == 'goal';
  final limit = (p['limitMinutes'] as int?) ?? 30;
  final metric = goal ? 'minutes' : ((p['metric'] as String?) ?? 'minutes');
  final window = (p['window'] as String?) ?? 'day';
  final rolling = (p['rollingMinutes'] as int?) ?? 60;
  final amount = metric == 'opens' ? '$limit opens' : _fmtMinutes(limit);
  final winStr = window == 'rolling' ? 'rolling(${rolling}m)' : window;
  final buf = StringBuffer(
    'quota ${goal ? 'goal' : 'limit'} $amount / $winStr',
  );

  final targets = targetMetaFromParams(p, fallbackLabels: node.targets);
  if (targets.isNotEmpty) {
    buf.write(' targets [${targets.map(_fmtTarget).join(', ')}]');
  }
  final counted = countedTargetsFromParams(p);
  if (counted.isNotEmpty) {
    buf.write(' counted [${counted.map(_fmtTarget).join(', ')}]');
  }
  final opts = <String>[
    if (p['perApp'] == true) 'per_app: true',
    if (p['countMedia'] == true) 'count_media: true',
  ];
  if (opts.isNotEmpty) buf.write(' (${opts.join(', ')})');
  return buf.toString();
}

String _fmtTarget(BasicTargetItem t) {
  final kind = t.kind.isEmpty ? 'app' : t.kind;
  final buf = StringBuffer('$kind ${_quote(t.id)}');
  if (t.label.isNotEmpty && t.label != t.id) {
    buf.write(' as ${_quote(t.label)}');
  }
  if (t.selectedSurfaces.isNotEmpty) {
    buf.write(' surfaces [${t.selectedSurfaces.map(_quote).join(', ')}]');
  }
  final defaultExt = kind == 'host' || kind == 'list'
      ? 'lockin.builtin.web'
      : 'lockin.builtin.apps';
  if (t.extensionId != null &&
      t.extensionId!.isNotEmpty &&
      t.extensionId != defaultExt) {
    buf.write(' ext ${_quote(t.extensionId!)}');
  }
  return buf.toString();
}

String _fmtDuration(PunishmentDuration d) => switch (d.kind) {
  PunishmentDurationKind.whileTriggered => 'while_triggered',
  PunishmentDurationKind.minutes => _fmtMinutes(d.value.clamp(1, 10080)),
  PunishmentDurationKind.restOfDay => 'rest_of_day',
  PunishmentDurationKind.days => '${d.value.clamp(1, 30)}d',
  PunishmentDurationKind.untilCleared => 'until_cleared',
};

String _fmtMinutes(int mins) =>
    mins >= 60 && mins % 60 == 0 ? '${mins ~/ 60}h' : '${mins}m';

String _fmtMs(int ms) =>
    ms >= 1000 && ms % 1000 == 0 ? '${ms ~/ 1000}s' : '${ms}ms';

String _fmtClock(int min) {
  final m = min.clamp(0, 1440);
  final h = (m ~/ 60).toString().padLeft(2, '0');
  final mm = (m % 60).toString().padLeft(2, '0');
  return '$h:$mm';
}

String _fmtDays(List<int> days) {
  final sorted = days.toSet().toList()..sort();
  if (sorted.isEmpty || sorted.length >= 7) return 'mon..sun';
  const names = ['mon', 'tue', 'wed', 'thu', 'fri', 'sat', 'sun'];
  if (sorted.length == 5 &&
      sorted[0] == 0 &&
      sorted[1] == 1 &&
      sorted[2] == 2 &&
      sorted[3] == 3 &&
      sorted[4] == 4) {
    return 'weekdays';
  }
  if (sorted.length == 2 && sorted[0] == 5 && sorted[1] == 6) {
    return 'weekends';
  }
  return '[${sorted.where((i) => i >= 0 && i < 7).map((i) => names[i]).join(', ')}]';
}

String _quote(String s) {
  final escaped = s
      .replaceAll('\\', '\\\\')
      .replaceAll('"', '\\"')
      .replaceAll('\n', '\\n')
      .replaceAll('\r', '\\r')
      .replaceAll('\t', '\\t');
  return '"$escaped"';
}
