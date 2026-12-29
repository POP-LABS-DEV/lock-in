import '../models/rule_flow_node.dart';
import 'flow_dsl_ast.dart';
import 'flow_dsl_token.dart';

/// Recursive-descent parser for Lock-In Flow DSL (`.lfl`), bounded to depth 16.
class FlowDslParser {
  FlowDslParser(this._tokens);

  static const int maxDepth = 16;

  final List<DslToken> _tokens;
  var _pos = 0;

  DslToken _peek([int offset = 0]) {
    final idx = _pos + offset;
    return _tokens[idx < _tokens.length ? idx : _tokens.length - 1];
  }

  DslToken _next() {
    final tok = _peek();
    if (_pos + 1 < _tokens.length) _pos++;
    return tok;
  }

  Never _fail(String message, [DslToken? at]) {
    final tok = at ?? _peek();
    throw DslParseException(
      FlowDslDiagnostic(
        line: tok.line,
        column: tok.column,
        offset: tok.offset,
        length: tok.length > 0 ? tok.length : 1,
        message: message,
      ),
    );
  }

  bool _eatIdent(String word) {
    final tok = _peek();
    if (tok.kind == DslTokenKind.ident &&
        tok.lexeme.toLowerCase() == word.toLowerCase()) {
      _next();
      return true;
    }
    return false;
  }

  String _expectIdent([String label = 'identifier']) {
    final tok = _next();
    if (tok.kind == DslTokenKind.ident) return tok.lexeme;
    _fail('Expected $label', tok);
  }

  String _expectString([String label = 'quoted string']) {
    final tok = _next();
    if (tok.kind == DslTokenKind.string) return tok.stringValue ?? '';
    _fail('Expected $label', tok);
  }

  bool _expectBool() {
    final tok = _next();
    if (tok.kind == DslTokenKind.ident) {
      final low = tok.lexeme.toLowerCase();
      if (low == 'true') return true;
      if (low == 'false') return false;
    }
    _fail("Expected 'true' or 'false'", tok);
  }

  void _expect(DslTokenKind kind, String label) {
    final tok = _next();
    if (tok.kind != kind) _fail("Expected '$label'", tok);
  }

  DslFlowAst parseFlow() {
    if (!(_eatIdent('flow') || _eatIdent('rule'))) {
      _fail("Expected 'flow' or 'rule' declaration");
    }
    final title = _expectString('flow title');
    _expect(DslTokenKind.lBrace, '{');

    String? id;
    var enabled = true;
    var profile = '';
    var deviceScopeMode = 'all';
    var deviceScopeIds = const <String>[];
    var exceptions = const <DslTargetAst>[];
    var domainAllowlist = false;
    var dnsBlock = true;
    var missingPolicy = 'unspecified';
    var missingMaxAgeMs = 0;
    var notifyBuddy = false;
    var expHeadline = '';
    var expDetail = '';
    var expNext = '';
    final detects = <DslDetectAst>[];
    DslExprAst? when;
    final branches = <DslThenBranchAst>[];

    while (_peek().kind != DslTokenKind.rBrace &&
        _peek().kind != DslTokenKind.eof) {
      final tok = _peek();
      if (tok.kind != DslTokenKind.ident) {
        _fail("Expected flow field or block ('detect', 'when', 'then')", tok);
      }
      final kw = _next().lexeme.toLowerCase();
      switch (kw) {
        case 'id':
          id = _expectString();
        case 'enabled':
          enabled = _expectBool();
        case 'profile':
          profile = _expectString();
        case 'devices':
          final scope = _parseDeviceScope();
          deviceScopeMode = scope.mode;
          deviceScopeIds = scope.ids;
        case 'except':
          exceptions = _parseTargetList();
        case 'domain_allowlist':
          domainAllowlist = _expectBool();
        case 'dns_block':
          dnsBlock = _expectBool();
        case 'missing_input':
          final mi = _parseMissingInput();
          missingPolicy = mi.policy;
          missingMaxAgeMs = mi.maxAgeMs;
        case 'notify_buddy':
          notifyBuddy = _expectBool();
        case 'explanation':
          final exp = _parseExplanation();
          expHeadline = exp.headline;
          expDetail = exp.detail;
          expNext = exp.next;
        case 'detect':
          _parseDetectBlock(detects);
        case 'when':
          final expr = _peek().kind == DslTokenKind.lBrace
              ? _parseBracedExpr()
              : _parseExpr(0);
          when = when == null ? expr : DslExprAnd([when, expr]);
        case 'then':
          branches.add(_parseThenBranch());
        default:
          _fail("Unknown flow field '$kw'", tok);
      }
    }
    _expect(DslTokenKind.rBrace, '}');
    if (_peek().kind != DslTokenKind.eof) {
      _fail('Unexpected trailing tokens after flow block');
    }

    return DslFlowAst(
      id: id,
      title: title,
      enabled: enabled,
      profile: profile,
      deviceScopeMode: deviceScopeMode,
      deviceScopeIds: deviceScopeIds,
      exceptions: exceptions,
      domainAllowlist: domainAllowlist,
      dnsBlock: dnsBlock,
      missingInputPolicy: missingPolicy,
      missingInputMaxAgeMs: missingMaxAgeMs,
      notifyBuddy: notifyBuddy,
      explanationHeadline: expHeadline,
      explanationDetail: expDetail,
      explanationNext: expNext,
      detects: detects,
      when: when,
      branches: branches,
    );
  }

  DslExprAst _parseBracedExpr() {
    _expect(DslTokenKind.lBrace, '{');
    final items = <DslExprAst>[_parseExpr(0)];
    while (_peek().kind != DslTokenKind.rBrace &&
        _peek().kind != DslTokenKind.eof) {
      items.add(_parseExpr(0));
    }
    _expect(DslTokenKind.rBrace, '}');
    return items.length == 1 ? items.single : DslExprAnd(items);
  }

  ({String mode, List<String> ids}) _parseDeviceScope() {
    final modeTok = _peek();
    final mode = _expectIdent('device scope').toLowerCase();
    return switch (mode) {
      'all' => (mode: 'all', ids: const <String>[]),
      'platforms' => (mode: 'platforms', ids: _parseStringOrIdentList()),
      'ids' || 'devices' => (mode: 'devices', ids: _parseStringOrIdentList()),
      _ => _fail("Unknown devices scope '$mode'", modeTok),
    };
  }

  ({String policy, int maxAgeMs}) _parseMissingInput() {
    final raw = _expectIdent('missing_input policy').toLowerCase();
    final policy = switch (raw) {
      'hold' => 'hold',
      'skip' => 'skip',
      'last_trusted' || 'lasttrusted' => 'lastTrusted',
      _ => 'unspecified',
    };
    var maxAgeMs = 0;
    if (_peek().kind == DslTokenKind.lParen) {
      for (final arg in _parseCallArgs()) {
        if (arg.name == 'max_age' && arg.value is DslDurationVal) {
          maxAgeMs = (arg.value as DslDurationVal).ms;
        }
      }
    }
    return (policy: policy, maxAgeMs: maxAgeMs);
  }

  ({String headline, String detail, String next}) _parseExplanation() {
    _expect(DslTokenKind.lBrace, '{');
    var headline = '';
    var detail = '';
    var next = '';
    while (_peek().kind != DslTokenKind.rBrace &&
        _peek().kind != DslTokenKind.eof) {
      final tok = _peek();
      final key = _expectIdent().toLowerCase();
      final val = _expectString();
      switch (key) {
        case 'headline':
          headline = val;
        case 'detail':
          detail = val;
        case 'next':
          next = val;
        default:
          _fail("Unknown explanation field '$key'", tok);
      }
    }
    _expect(DslTokenKind.rBrace, '}');
    return (headline: headline, detail: detail, next: next);
  }

  void _parseDetectBlock(List<DslDetectAst> out) {
    if (_peek().kind == DslTokenKind.lBrace) {
      _next();
      while (_peek().kind != DslTokenKind.rBrace &&
          _peek().kind != DslTokenKind.eof) {
        out.add(_parseDetectStmt());
      }
      _expect(DslTokenKind.rBrace, '}');
    } else {
      out.add(_parseDetectStmt());
    }
  }

  DslDetectAst _parseDetectStmt() {
    final tok = _peek();
    final kw = _expectIdent('detect block').toLowerCase();
    return switch (kw) {
      'apps' || 'targets' => DslDetectTargets(_parseTargetList()),
      'every_app' => const DslDetectEveryApp(),
      'quota' => _parseDetectQuota(),
      'vision' => _parseDetectVision(),
      'keywords' => _parseDetectKeywords(),
      _ => _fail("Unknown detect statement '$kw'", tok),
    };
  }

  DslDetectQuota _parseDetectQuota() {
    final dirTok = _peek();
    final dir = _expectIdent("'limit' or 'goal'").toLowerCase();
    if (dir != 'limit' && dir != 'goal') {
      _fail("Expected 'limit' or 'goal', found '$dir'", dirTok);
    }
    final isGoal = dir == 'goal';
    final amountTok = _next();
    int limit;
    String metric;
    if (amountTok.kind == DslTokenKind.durationMs) {
      limit = ((amountTok.intValue ?? 60000) ~/ 60000).clamp(1, 1440);
      metric = 'minutes';
    } else if (amountTok.kind == DslTokenKind.intLiteral) {
      limit = (amountTok.intValue ?? 30).clamp(1, 1440);
      if (_eatIdent('opens') || _eatIdent('open')) {
        metric = 'opens';
      } else {
        _eatIdent('min');
        _eatIdent('minutes');
        metric = 'minutes';
      }
    } else {
      _fail('Expected quota amount (e.g. 30m or 5 opens)', amountTok);
    }

    _expect(DslTokenKind.slash, '/');
    final winTok = _peek();
    final winName = _expectIdent('quota window').toLowerCase();
    var rolling = 60;
    if (winName != 'day' && winName != 'hour' && winName != 'rolling') {
      _fail("Unknown quota window '$winName'", winTok);
    }
    if (winName == 'rolling' && _peek().kind == DslTokenKind.lParen) {
      final args = _parseCallArgs();
      if (args.isNotEmpty) {
        rolling = _valueToMinutes(args.first.value, winTok);
      }
    }

    var perApp = false;
    var countMedia = false;
    var targets = const <DslTargetAst>[];
    var counted = const <DslTargetAst>[];
    while (true) {
      if (_eatIdent('targets') || _eatIdent('on')) {
        targets = _parseTargetList();
      } else if (_eatIdent('counted')) {
        counted = _parseTargetList();
      } else if (_peek().kind == DslTokenKind.lParen) {
        for (final arg in _parseCallArgs()) {
          switch (arg.name) {
            case 'per_app':
              if (arg.value is bool) perApp = arg.value as bool;
            case 'count_media':
              if (arg.value is bool) countMedia = arg.value as bool;
            case 'counted':
              counted = _valueToTargets(arg.value);
            case 'targets':
              targets = _valueToTargets(arg.value);
          }
        }
      } else {
        break;
      }
    }

    return DslDetectQuota(
      isGoal: isGoal,
      limit: limit,
      metric: metric,
      window: winName,
      rollingMinutes: rolling,
      perApp: perApp,
      countMedia: countMedia,
      targets: targets,
      counted: counted,
    );
  }

  DslDetectVision _parseDetectVision() {
    var categories = <String>['adult'];
    var sampleMs = 0;
    var settleMs = 200;
    double? marqo;
    double? freepik;
    if (_eatIdent('categories')) {
      categories = _parseStringOrIdentList();
    }
    if (_peek().kind == DslTokenKind.lParen) {
      for (final arg in _parseCallArgs()) {
        switch (arg.name) {
          case 'categories':
            categories = _valueToStrings(arg.value);
          case 'sample':
            if (arg.value is DslDurationVal) {
              sampleMs = (arg.value as DslDurationVal).ms.clamp(0, 120000);
            }
          case 'settle':
            if (arg.value is DslDurationVal) {
              settleMs = (arg.value as DslDurationVal).ms.clamp(50, 3000);
            }
          case 'marqo':
            marqo = _valueToDouble(arg.value);
          case 'freepik':
            freepik = _valueToDouble(arg.value);
        }
      }
    }
    return DslDetectVision(
      categories: categories.isEmpty ? const ['adult'] : categories,
      sampleMs: sampleMs,
      settleMs: settleMs,
      marqo: marqo,
      freepik: freepik,
    );
  }

  DslDetectKeywords _parseDetectKeywords() {
    final words = _parseStringOrIdentList();
    var smartFilter = false;
    var scope = 'allExceptExempt';
    var scan = const <String>[];
    var exempt = const <String>[];
    if (_peek().kind == DslTokenKind.lParen) {
      final start = _peek();
      final seen = <String?>{};
      for (final arg in _parseCallArgs()) {
        if (!seen.add(arg.name)) {
          _fail('Duplicate keyword option: ${arg.name}', start);
        }
        switch (arg.name) {
          case 'browser':
            smartFilter = switch (arg.value) {
              'smart_filter' => true,
              'strict_block' => false,
              _ => _fail('Expected smart_filter or strict_block', start),
            };
          case 'scope':
            scope = switch (arg.value) {
              'only_listed' ||
              'selected_packages_only' ||
              'onlyListed' => 'onlyListed',
              'browsers_only' || 'browsersOnly' => 'browsersOnly',
              'all_except_exempt' || 'allExceptExempt' => 'allExceptExempt',
              _ => _fail('Unknown keyword scan scope', start),
            };
          case 'scan':
            scan = _valueToStrings(arg.value);
          case 'exempt':
            exempt = _valueToStrings(arg.value);
          default:
            _fail('Unknown keyword option: ${arg.name}', start);
        }
      }
    }
    return DslDetectKeywords(
      words: words,
      smartFilter: smartFilter,
      scope: scope,
      scanPackages: scan,
      exemptPackages: exempt,
    );
  }

  DslThenBranchAst _parseThenBranch() {
    String? title;
    if (_peek().kind == DslTokenKind.string) {
      title = _expectString();
    }
    _expect(DslTokenKind.lBrace, '{');

    DslExprAst? when;
    FlowNodeKind? kind;
    var matchDetected = true;
    var targets = const <DslTargetAst>[];
    var duration = const PunishmentDuration.whileTriggered();
    DslExprAst? clearWhen;
    DslTargetAst? redirectTarget;
    AlarmAudioConfig? alarmConfig;
    var stopMedia = false;
    var abandonAudioFocus = false;
    var disableNotifications = false;
    var notifyBuddy = false;
    var instead = '';
    final params = <String, Object?>{};

    while (_peek().kind != DslTokenKind.rBrace &&
        _peek().kind != DslTokenKind.eof) {
      final tok = _peek();
      final kw = _expectIdent('then statement').toLowerCase();
      switch (kw) {
        case 'when':
          final expr = _peek().kind == DslTokenKind.lBrace
              ? _parseBracedExpr()
              : _parseExpr(0);
          when = when == null ? expr : DslExprAnd([when, expr]);
        case 'warn':
          _eatIdent('detected');
          if (_eatIdent('for')) duration = _parseDuration();
          kind = FlowNodeKind.notifyBuddy;
          params['warnOnly'] = true;
        case 'block' || 'close' || 'suspend' || 'hide_surface':
          final t = _parseActionTarget();
          matchDetected = t.detected;
          targets = t.targets;
          if (_eatIdent('for')) duration = _parseDuration();
          kind = switch (kw) {
            'close' => FlowNodeKind.closeApp,
            'suspend' => FlowNodeKind.suspendApp,
            'hide_surface' => FlowNodeKind.hideSurface,
            _ => FlowNodeKind.blockScreen,
          };
        case 'stop_media':
          if (_isNextBool()) {
            stopMedia = _expectBool();
          } else {
            final t = _parseActionTarget();
            matchDetected = t.detected;
            targets = t.targets;
            if (_peek().kind == DslTokenKind.lParen) {
              for (final arg in _parseCallArgs()) {
                if (arg.name == 'abandon_audio_focus' && arg.value is bool) {
                  abandonAudioFocus = arg.value as bool;
                }
              }
            }
            if (_eatIdent('for')) duration = _parseDuration();
            kind = FlowNodeKind.stopMedia;
            stopMedia = true;
          }
        case 'redirect':
          _eatIdent('to');
          redirectTarget = _parseSingleTarget();
          if (_eatIdent('for')) duration = _parseDuration();
          kind = FlowNodeKind.redirect;
        case 'alarm':
          var sound = 'morning_bell';
          var volume = 100;
          var repeat = 5;
          final args = _peek().kind == DslTokenKind.lParen
              ? _parseCallArgs()
              : _parseInlineNamedArgs();
          for (final arg in args) {
            switch (arg.name) {
              case 'sound':
                sound = '${arg.value ?? 'morning_bell'}';
              case 'volume':
                if (arg.value is DslPercentVal) {
                  volume = (arg.value as DslPercentVal).percent.clamp(10, 100);
                } else if (arg.value is int) {
                  volume = (arg.value as int).clamp(10, 100);
                }
              case 'repeat':
                repeat = _valueToMinutes(arg.value, tok);
            }
          }
          if (_eatIdent('for')) duration = _parseDuration();
          kind = FlowNodeKind.ringAlarm;
          alarmConfig = AlarmAudioConfig(
            toneId: sound,
            toneLabel: sound == 'morning_bell'
                ? 'Morning Bell (Default)'
                : sound,
            volumePercent: volume,
            repeatIntervalMinutes: repeat.clamp(1, 60),
          );
        case 'pause':
          final sec = _parseSeconds();
          if (_eatIdent('for')) duration = _parseDuration();
          kind = FlowNodeKind.mindfulPause;
          params['pauseSeconds'] = sec;
        case 'why_prompt':
          var minChars = 15;
          final args = _peek().kind == DslTokenKind.lParen
              ? _parseCallArgs()
              : _parseInlineNamedArgs();
          for (final arg in args) {
            if (arg.value is int) minChars = (arg.value as int).clamp(1, 300);
          }
          kind = FlowNodeKind.whyPrompt;
          params['minChars'] = minChars;
        case 'delay':
          final sec = _parseSeconds();
          var leave = 'restart';
          if (_peek().kind == DslTokenKind.lParen) {
            for (final arg in _parseCallArgs()) {
              if (arg.name == 'leave') {
                leave = '${arg.value ?? 'restart'}' == 'keep'
                    ? 'keep'
                    : 'restart';
              }
            }
          }
          kind = FlowNodeKind.timedDelay;
          params['delaySeconds'] = sec;
          params['leavePolicy'] = leave;
        case 'display_filter':
          var grayscale = true;
          var dim = 0;
          var mute = false;
          for (final arg in _parseCallArgs()) {
            switch (arg.name) {
              case 'grayscale':
                if (arg.value is bool) grayscale = arg.value as bool;
              case 'dim' || 'dim_percent':
                if (arg.value is DslPercentVal) {
                  dim = (arg.value as DslPercentVal).percent.clamp(0, 90);
                } else if (arg.value is int) {
                  dim = (arg.value as int).clamp(0, 90);
                }
              case 'mute_notifications':
                if (arg.value is bool) mute = arg.value as bool;
            }
          }
          kind = FlowNodeKind.displayFilter;
          params['grayscale'] = grayscale;
          params['dimPercent'] = dim;
          params['muteNotifications'] = mute;
        case 'ping':
          var interval = 5;
          var vibrate = true;
          var sound = false;
          for (final arg in _parseCallArgs()) {
            switch (arg.name) {
              case 'every' || 'interval':
                interval = _valueToMinutes(arg.value, tok);
              case 'vibrate':
                if (arg.value is bool) vibrate = arg.value as bool;
              case 'sound':
                if (arg.value is bool) sound = arg.value as bool;
            }
          }
          kind = FlowNodeKind.periodicPing;
          params['pingIntervalMinutes'] = interval.clamp(1, 180);
          params['pingVibrate'] = vibrate;
          params['pingSound'] = sound;
        case 'for':
          duration = _parseDuration();
        case 'clear_when':
          clearWhen = _peek().kind == DslTokenKind.lBrace
              ? _parseBracedExpr()
              : _parseExpr(0);
        case 'abandon_audio_focus':
          abandonAudioFocus = _expectBool();
        case 'disable_notifications':
          disableNotifications = _expectBool();
        case 'notify_buddy':
          if (_isNextBool()) {
            notifyBuddy = _expectBool();
          } else {
            kind = FlowNodeKind.notifyBuddy;
            notifyBuddy = true;
          }
        case 'instead':
          instead = _expectString();
        case 'escalate':
          params['escalationSteps'] = _parseEscalateBlock();
        default:
          _fail("Unknown statement '$kw' in 'then' block", tok);
      }
    }
    _expect(DslTokenKind.rBrace, '}');
    if (kind == null) {
      _fail(
        "'then' block must include a punishment action (e.g. block, close, alarm)",
      );
    }

    return DslThenBranchAst(
      title: title,
      when: when,
      kind: kind,
      matchDetected: matchDetected,
      targets: targets,
      duration: duration,
      clearWhen: clearWhen,
      redirectTarget: redirectTarget,
      alarmConfig: alarmConfig,
      stopMedia: stopMedia,
      abandonAudioFocus: abandonAudioFocus,
      disableNotifications: disableNotifications,
      notifyBuddy: notifyBuddy,
      instead: instead,
      params: params,
    );
  }

  List<Map<String, Object?>> _parseEscalateBlock() {
    _expect(DslTokenKind.lBrace, '{');
    final steps = <Map<String, Object?>>[];
    while (_peek().kind != DslTokenKind.rBrace &&
        _peek().kind != DslTokenKind.eof) {
      if (!_eatIdent('attempt')) {
        _fail("Expected 'attempt <N>: <action>'");
      }
      final numTok = _next();
      if (numTok.kind != DslTokenKind.intLiteral) {
        _fail('Expected attempt number', numTok);
      }
      final attempt = (numTok.intValue ?? 2).clamp(1, 100);
      _expect(DslTokenKind.colon, ':');
      final rawAct = _expectIdent('action').toLowerCase();
      final act = switch (rawAct) {
        'warn' => 'warn',
        'pause' || 'reflect' => 'reflect',
        'why_prompt' || 'whyprompt' => 'whyPrompt',
        'close' => 'close',
        'suspend' => 'suspend',
        _ => 'block',
      };
      _eatIdent('detected');
      _eatIdent('for');
      var lockoutMin = 0;
      if (_peek().kind == DslTokenKind.durationMs) {
        final dTok = _next();
        lockoutMin = ((dTok.intValue ?? 0) ~/ 60000).clamp(0, 10080);
      }
      steps.add({
        'fromAttempt': attempt,
        'action': act,
        'lockoutMinutes': lockoutMin,
      });
    }
    _expect(DslTokenKind.rBrace, '}');
    return steps;
  }

  bool _isNextBool() {
    final tok = _peek();
    if (tok.kind != DslTokenKind.ident) return false;
    final low = tok.lexeme.toLowerCase();
    return low == 'true' || low == 'false';
  }

  ({bool detected, List<DslTargetAst> targets}) _parseActionTarget() {
    if (_eatIdent('detected')) {
      return (detected: true, targets: const <DslTargetAst>[]);
    }
    if (_peek().kind == DslTokenKind.lBracket) {
      return (detected: false, targets: _parseTargetList());
    }
    return (detected: true, targets: const <DslTargetAst>[]);
  }

  PunishmentDuration _parseDuration() {
    final tok = _next();
    if (tok.kind == DslTokenKind.ident) {
      return switch (tok.lexeme.toLowerCase()) {
        'while_triggered' ||
        'while_active' => const PunishmentDuration.whileTriggered(),
        'rest_of_day' => const PunishmentDuration.restOfDay(),
        'until_cleared' => const PunishmentDuration.untilCleared(),
        final other => _fail("Unknown duration '$other'", tok),
      };
    }
    if (tok.kind == DslTokenKind.durationMs) {
      final ms = tok.intValue ?? 0;
      if (ms >= 86400000 && ms % 86400000 == 0) {
        return PunishmentDuration.days((ms ~/ 86400000).clamp(1, 30));
      }
      return PunishmentDuration.minutes((ms ~/ 60000).clamp(1, 10080));
    }
    _fail(
      'Expected duration (while_triggered, 30m, 2h, rest_of_day, 3d, until_cleared)',
      tok,
    );
  }

  int _parseSeconds() {
    final tok = _next();
    if (tok.kind == DslTokenKind.durationMs) {
      return ((tok.intValue ?? 15000) ~/ 1000).clamp(1, 300);
    }
    if (tok.kind == DslTokenKind.intLiteral) {
      return (tok.intValue ?? 15).clamp(1, 300);
    }
    _fail('Expected seconds duration (e.g. 15s)', tok);
  }

  DslExprAst _parseExpr(int depth) => _parseOr(depth);

  DslExprAst _parseOr(int depth) {
    if (depth > maxDepth) _fail('Condition nesting depth exceeds maximum (16)');
    final items = <DslExprAst>[_parseAnd(depth + 1)];
    while (_eatIdent('or')) {
      items.add(_parseAnd(depth + 1));
    }
    return items.length == 1 ? items.single : DslExprOr(items);
  }

  DslExprAst _parseAnd(int depth) {
    if (depth > maxDepth) _fail('Condition nesting depth exceeds maximum (16)');
    final items = <DslExprAst>[_parseUnary(depth + 1)];
    while (_eatIdent('and')) {
      items.add(_parseUnary(depth + 1));
    }
    return items.length == 1 ? items.single : DslExprAnd(items);
  }

  DslExprAst _parseUnary(int depth) {
    if (depth > maxDepth) _fail('Condition nesting depth exceeds maximum (16)');
    if (_eatIdent('not')) {
      if (_peek().kind == DslTokenKind.lParen) {
        _next();
        final inner = _parseExpr(depth + 1);
        _expect(DslTokenKind.rParen, ')');
        return DslExprNot(inner);
      }
      return DslExprNot(_parseUnary(depth + 1));
    }
    if (_peek().kind == DslTokenKind.op && _peek().lexeme == '!') {
      _next();
      return DslExprNot(_parseUnary(depth + 1));
    }
    return _parsePrimary(depth + 1);
  }

  DslExprAst _parsePrimary(int depth) {
    if (depth > maxDepth) _fail('Condition nesting depth exceeds maximum (16)');
    if (_peek().kind == DslTokenKind.lParen) {
      _next();
      final inner = _parseExpr(depth + 1);
      _expect(DslTokenKind.rParen, ')');
      return inner;
    }
    final tok = _peek();
    final name = _expectIdent('condition').toLowerCase();
    if (name == 'all' || name == 'any') {
      _expect(DslTokenKind.lParen, '(');
      final items = <DslExprAst>[];
      while (_peek().kind != DslTokenKind.rParen &&
          _peek().kind != DslTokenKind.eof) {
        items.add(_parseExpr(depth + 1));
        if (_peek().kind == DslTokenKind.comma) {
          _next();
        } else {
          break;
        }
      }
      _expect(DslTokenKind.rParen, ')');
      if (items.isEmpty) {
        _fail("'$name(...)' requires at least one condition", tok);
      }
      return name == 'all' ? DslExprAnd(items) : DslExprOr(items);
    }
    final args = _parseCallArgs();
    return DslExprCall(
      name: name,
      args: args,
      line: tok.line,
      column: tok.column,
      offset: tok.offset,
      length: tok.length,
    );
  }

  List<DslArgAst> _parseCallArgs() {
    _expect(DslTokenKind.lParen, '(');
    final args = <DslArgAst>[];
    while (_peek().kind != DslTokenKind.rParen &&
        _peek().kind != DslTokenKind.eof) {
      String? name;
      if (_peek().kind == DslTokenKind.ident &&
          _peek(1).kind == DslTokenKind.colon) {
        name = _expectIdent().toLowerCase();
        _next();
      }
      args.add(DslArgAst(name: name, value: _parseValue()));
      if (_peek().kind == DslTokenKind.comma) {
        _next();
      } else {
        break;
      }
    }
    _expect(DslTokenKind.rParen, ')');
    return args;
  }

  List<DslArgAst> _parseInlineNamedArgs() {
    final args = <DslArgAst>[];
    while (_peek().kind == DslTokenKind.ident &&
        _peek(1).kind == DslTokenKind.colon) {
      final name = _expectIdent().toLowerCase();
      _next();
      args.add(DslArgAst(name: name, value: _parseValue()));
      if (_peek().kind == DslTokenKind.comma) {
        _next();
      } else {
        break;
      }
    }
    return args;
  }

  Object? _parseValue() {
    final tok = _peek();
    switch (tok.kind) {
      case DslTokenKind.string:
        _next();
        return tok.stringValue ?? '';
      case DslTokenKind.intLiteral:
        _next();
        return tok.intValue ?? 0;
      case DslTokenKind.floatLiteral:
        _next();
        return tok.doubleValue ?? 0.0;
      case DslTokenKind.durationMs:
        _next();
        return DslDurationVal(tok.intValue ?? 0);
      case DslTokenKind.percent:
        _next();
        return DslPercentVal(tok.intValue ?? 0);
      case DslTokenKind.timeLiteral:
        _next();
        final start = tok.intValue ?? 0;
        _expect(DslTokenKind.dotDot, '..');
        final endTok = _next();
        if (endTok.kind != DslTokenKind.timeLiteral) {
          _fail('Expected end time after ".." (e.g. 20:00..06:00)', endTok);
        }
        return DslTimeRangeVal(start, endTok.intValue ?? 0);
      case DslTokenKind.lBracket:
        _next();
        final items = <Object?>[];
        while (_peek().kind != DslTokenKind.rBracket &&
            _peek().kind != DslTokenKind.eof) {
          items.add(_parseValue());
          if (_peek().kind == DslTokenKind.comma) {
            _next();
          } else {
            break;
          }
        }
        _expect(DslTokenKind.rBracket, ']');
        return items;
      case DslTokenKind.ident:
        final low = tok.lexeme.toLowerCase();
        if (low == 'true') {
          _next();
          return true;
        }
        if (low == 'false') {
          _next();
          return false;
        }
        if (const {
              'app',
              'host',
              'list',
              'app_list',
              'surface',
              'back',
            }.contains(low) &&
            (_peek(1).kind == DslTokenKind.string ||
                _peek(1).kind == DslTokenKind.lParen)) {
          return _parseSingleTarget();
        }
        final word = _next().lexeme;
        if (_peek().kind == DslTokenKind.dotDot) {
          _next();
          final end = _expectIdent();
          return '$word..$end';
        }
        if (_peek().kind == DslTokenKind.lParen) {
          return DslNestedCallVal(low, _parseCallArgs());
        }
        return word;
      case DslTokenKind.op:
        _next();
        return tok.lexeme;
      default:
        _fail('Expected value', tok);
    }
  }

  List<DslTargetAst> _parseTargetList() {
    _expect(DslTokenKind.lBracket, '[');
    final items = <DslTargetAst>[];
    while (_peek().kind != DslTokenKind.rBracket &&
        _peek().kind != DslTokenKind.eof) {
      items.add(_parseSingleTarget());
      if (_peek().kind == DslTokenKind.comma) {
        _next();
      } else {
        break;
      }
    }
    _expect(DslTokenKind.rBracket, ']');
    return items;
  }

  DslTargetAst _parseSingleTarget() {
    if (_peek().kind == DslTokenKind.string) {
      final label = _expectString();
      var key = label;
      var kind = 'app';
      String? ext;
      var surfaces = const <String>[];
      if (_peek().kind == DslTokenKind.lParen) {
        for (final arg in _parseCallArgs()) {
          switch (arg.name) {
            case null:
              if (arg.value is String) key = arg.value as String;
            case 'kind':
              kind = '${arg.value ?? 'app'}';
            case 'ext':
              if (arg.value is String) ext = arg.value as String;
            case 'surfaces':
              surfaces = _valueToStrings(arg.value);
          }
        }
      }
      return DslTargetAst(
        kind: kind,
        key: key,
        label: label,
        extensionId: ext,
        surfaces: surfaces,
      );
    }
    final kind = _expectIdent('target kind').toLowerCase();
    if (_peek().kind == DslTokenKind.lParen) {
      final args = _parseCallArgs();
      var key = '';
      var label = '';
      String? ext;
      var surfaces = const <String>[];
      for (final (idx, arg) in args.indexed) {
        switch (arg.name) {
          case null when idx == 0:
            key = '${arg.value ?? ''}';
          case null when idx == 1:
            label = '${arg.value ?? ''}';
          case 'key' || 'id':
            key = '${arg.value ?? ''}';
          case 'label' || 'name' || 'as':
            label = '${arg.value ?? ''}';
          case 'ext':
            if (arg.value is String) ext = arg.value as String;
          case 'surfaces':
            surfaces = _valueToStrings(arg.value);
        }
      }
      if (key.isEmpty) _fail('Expected target key');
      return DslTargetAst(
        kind: kind,
        key: key,
        label: label.isEmpty ? key : label,
        extensionId: ext,
        surfaces: surfaces,
      );
    }
    final key = _expectString('target key');
    var label = key;
    String? ext;
    var surfaces = const <String>[];
    while (true) {
      if (_eatIdent('as')) {
        label = _expectString('target label');
      } else if (_eatIdent('ext')) {
        ext = _expectString('extension id');
      } else if (_eatIdent('surfaces')) {
        surfaces = _parseStringOrIdentList();
      } else {
        break;
      }
    }
    return DslTargetAst(
      kind: kind,
      key: key,
      label: label,
      extensionId: ext,
      surfaces: surfaces,
    );
  }

  List<String> _parseStringOrIdentList() {
    _expect(DslTokenKind.lBracket, '[');
    final out = <String>[];
    while (_peek().kind != DslTokenKind.rBracket &&
        _peek().kind != DslTokenKind.eof) {
      final tok = _next();
      if (tok.kind == DslTokenKind.string) {
        out.add(tok.stringValue ?? '');
      } else if (tok.kind == DslTokenKind.ident) {
        out.add(tok.lexeme);
      } else {
        _fail('Expected string or identifier in list', tok);
      }
      if (_peek().kind == DslTokenKind.comma) {
        _next();
      } else {
        break;
      }
    }
    _expect(DslTokenKind.rBracket, ']');
    return out;
  }

  int _valueToMinutes(Object? val, DslToken tok) {
    if (val is DslDurationVal) return (val.ms ~/ 60000).clamp(1, 1440);
    if (val is int) return val.clamp(1, 1440);
    _fail('Expected duration in minutes', tok);
  }

  double? _valueToDouble(Object? val) {
    if (val is double) return val;
    if (val is int) return val.toDouble();
    if (val is DslPercentVal) return val.percent / 100.0;
    return null;
  }

  List<String> _valueToStrings(Object? val) {
    if (val is List) return [for (final v in val) '$v'];
    if (val is String) return [val];
    return const [];
  }

  List<DslTargetAst> _valueToTargets(Object? val) {
    if (val is List) {
      return [
        for (final item in val)
          if (item is DslTargetAst)
            item
          else if (item is String)
            DslTargetAst(kind: 'app', key: item, label: item),
      ];
    }
    if (val is DslTargetAst) return [val];
    return const [];
  }
}
