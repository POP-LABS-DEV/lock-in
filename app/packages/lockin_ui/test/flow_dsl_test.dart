import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lockin_ui/lockin_ui.dart';

void main() {
  group('Flow DSL Parser, Compiler, and Printer', () {
    test('parses and round-trips a complete multi-condition flow', () {
      const source = '''
flow "Evening Habit Guard" {
  id "evening-habits"
  enabled true
  profile "evening"
  devices platforms [android, linux]
  except [host "thp.ca"]
  dns_block true
  missing_input hold

  detect {
    apps [
      app "com.discord" as "Discord",
      host "youtube.com" as "YouTube",
      list "porn" as "Adult",
    ]
  }

  when schedule(20:00..06:00, days: [mon, tue, wed, thu, fri])
    and (signal("com.example.habits", "evening_done", op: eq, value: false, fail_closed: true)
      or not profile("weekend"))

  then "Close Distractions" {
    close detected for 2h
    stop_media true
    disable_notifications true
    instead "Finish evening habits first."
    clear_when signal("com.example.habits", "evening_done", op: eq, value: true)
    escalate {
      attempt 1: warn
      attempt 2: block
    }
  }

  then "Habit Reminder" {
    alarm sound: "morning_bell", volume: 90%, repeat: 5m, protected: true for until_cleared
  }
}
''';

      final parsed = parseFlowDsl(source);
      expect(
        parsed.isValid,
        isTrue,
        reason: parsed.diagnostics.map((d) => d.message).join('; '),
      );
      final graph = parsed.graph!;
      expect(graph.id, 'evening-habits');
      expect(graph.title, 'Evening Habit Guard');
      expect(graph.enabled, isTrue);
      expect(graph.profileId, 'evening');
      expect(graph.deviceScopeMode, 'platforms');
      expect(graph.deviceScopeIds, ['android', 'linux']);
      expect(graph.exceptions.single.id, 'thp.ca');
      expect(graph.missingInputPolicy, 'hold');

      final detect = graph.nodes.firstWhere(
        (n) => n.kind == FlowNodeKind.appOrSite,
      );
      expect(detect.targets, ['Discord', 'YouTube', 'Adult']);

      final punishNodes = graph.nodes
          .where((n) => n.category == FlowNodeCategory.punish)
          .toList();
      expect(punishNodes, hasLength(2));
      expect(punishNodes[0].kind, FlowNodeKind.closeApp);
      expect(punishNodes[0].duration, const PunishmentDuration.minutes(120));
      expect(punishNodes[0].stopMedia, isTrue);
      expect(punishNodes[0].disableNotifications, isTrue);
      expect(punishNodes[1].kind, FlowNodeKind.ringAlarm);
      expect(punishNodes[1].duration.kind, PunishmentDurationKind.untilCleared);
      expect(punishNodes[1].alarmConfig?.isProtected, isTrue);
      expect(graph.edges.any((e) => e.kind == FlowEdgeKind.clear), isTrue);

      // Round-trip through canonical printer and re-parse.
      final formatted = formatFlowDsl(graph);
      expect(formatted, contains('flow "Evening Habit Guard"'));
      expect(formatted, contains('clear_when'));
      expect(formatted, contains('escalate'));

      final reparsed = parseFlowDsl(formatted);
      expect(
        reparsed.isValid,
        isTrue,
        reason: reparsed.diagnostics.map((d) => d.message).join('; '),
      );
      expect(reparsed.graph!.title, graph.title);
      expect(reparsed.graph!.id, graph.id);
      expect(
        reparsed.graph!.nodes
            .where((n) => n.category == FlowNodeCategory.punish)
            .length,
        2,
      );
    });

    test(
      'supports every_app, vision, keywords, quota, cooldown, and signals',
      () {
        const source = '''
flow "Deep Focus Stack" {
  except [app "com.ichi2.anki" as "Anki"]

  detect {
    every_app
    vision categories ["adult", "gambling"]
    keywords ["spoiler", "shorts"]
  }

  when quota(limit: 30m, window: rolling(90m), per_app: true)
    and cooldown(use: 20m, rest: 10m)
    and signal("ext.custom", "focus_flag", op: eq, value: true, fail_closed: true)

  then {
    block detected for 45m
  }
}
''';

        final parsed = parseFlowDsl(source);
        expect(
          parsed.isValid,
          isTrue,
          reason: parsed.diagnostics.map((d) => d.message).join('; '),
        );
        final graph = parsed.graph!;
        expect(
          graph.nodes.any((n) => n.params['everythingMode'] == true),
          isTrue,
        );
        expect(
          graph.nodes.any((n) => n.kind == FlowNodeKind.screenVision),
          isTrue,
        );
        expect(graph.nodes.any((n) => n.kind == FlowNodeKind.keywords), isTrue);
        expect(
          graph.nodes.any((n) => n.kind == FlowNodeKind.usageQuota),
          isTrue,
        );
        expect(graph.nodes.any((n) => n.kind == FlowNodeKind.cooldown), isTrue);
        expect(
          graph.nodes.any((n) => n.kind == FlowNodeKind.extensionSignal),
          isTrue,
        );

        final formatted = formatFlowDsl(graph);
        final again = parseFlowDsl(formatted);
        expect(
          again.isValid,
          isTrue,
          reason: again.diagnostics.map((d) => d.message).join('; '),
        );
      },
    );

    test('reports exact line and column diagnostics on syntax errors', () {
      const bad = '''
flow "Broken" {
  detect apps [app "com.discord"]
  when schedule(25:00..06:00)
  then {
    block detected for 30m
  }
}
''';
      final result = parseFlowDsl(bad);
      expect(result.isValid, isFalse);
      expect(result.diagnostics, isNotEmpty);
      expect(result.diagnostics.first.line, 3);
      expect(result.diagnostics.first.column, greaterThan(0));
    });

    test('rejects points, streaks, and score signal guardrails', () {
      const gamified = '''
flow "Guardrail Test" {
  detect apps [app "com.discord"]
  when signal("ext.game", "streak", op: ge, value: 3)
  then {
    block detected for 30m
  }
}
''';
      final result = parseFlowDsl(gamified);
      expect(result.isValid, isFalse);
      expect(
        result.diagnostics.any(
          (d) =>
              d.message.toLowerCase().contains('streak') ||
              d.message.toLowerCase().contains('point') ||
              d.message.toLowerCase().contains('score'),
        ),
        isTrue,
      );
    });

    test('rejects excessive boolean nesting depth', () {
      final deep = '${'not ' * 40}profile("work")';
      final source =
          '''
flow "Too Deep" {
  detect apps [app "com.discord"]
  when $deep
  then { block detected for 15m }
}
''';
      final result = parseFlowDsl(source);
      expect(result.isValid, isFalse);
      expect(result.diagnostics, isNotEmpty);
    });
  });

  group('FlowCodeEditorPane widget', () {
    testWidgets('edits DSL live, shows errors, formats, and reverts', (
      tester,
    ) async {
      final initial = RuleFlowGraph.fromBasicModel(
        const BasicRuleModel(
          id: 'discord-night',
          title: 'Night Discord',
          targets: [BasicTargetItem(id: 'com.discord', label: 'Discord')],
          whenKind: BasicWhenKind.window,
        ),
      );
      RuleFlowGraph? latest;
      List<FlowDslDiagnostic> lastDiags = const [];

      await tester.pumpWidget(
        MaterialApp(
          theme: LockinTheme.dark(),
          home: Scaffold(
            body: FlowCodeEditorPane(
              graph: initial,
              onGraphParsed: (g) => latest = g,
              onDiagnosticsChanged: (d) => lastDiags = d,
            ),
          ),
        ),
      );
      await tester.pump();

      expect(find.text('Flow DSL · Synced'), findsOneWidget);
      final field = find.byKey(const Key('flow-code-textfield'));
      expect(field, findsOneWidget);

      // Introduce a syntax error.
      await tester.enterText(field, 'flow "Broken" {');
      await tester.pump();
      expect(lastDiags.where((d) => !d.isWarning), isNotEmpty);
      expect(find.text('1 syntax issue'), findsOneWidget);
      expect(latest, isNull);

      // Revert restores last valid graph text.
      await tester.tap(find.byKey(const Key('flow-code-revert')));
      await tester.pump();
      expect(find.text('Flow DSL · Synced'), findsOneWidget);

      // Enter valid edited DSL and verify live graph update.
      await tester.enterText(
        field,
        'flow "Focus Lock" {\n  detect apps [app "com.discord" as "Discord"]\n  then {\n    close detected for 30m\n  }\n}',
      );
      await tester.pump();
      expect(latest, isNotNull);
      expect(latest!.title, 'Focus Lock');
      expect(latest!.nodes.any((n) => n.kind == FlowNodeKind.closeApp), isTrue);

      // Format button runs cleanly.
      await tester.tap(find.byKey(const Key('flow-code-format')));
      await tester.pump();
      expect(find.text('Flow DSL · Synced'), findsOneWidget);
    });

    test('parses warn ladder, counted goal quota, companion signal, and paren targets', () {
      const src = '''
flow "Anki & Habits" {
  id "anki-habits"
  detect {
    apps [app("com.google.android.youtube", "YouTube")]
  }
  when {
    quota(mode: goal, limit: 20m, window: day, counted: [app "com.ichi2.anki" as "Anki"])
    schedule(20:00..06:00, days: mon..sun)
  }
  then "Warn then Block" {
    warn
    clear_when {
      signal("com.example.habits", "evening_done", op: eq, value: true)
    }
    escalate {
      attempt 2: block detected for 1h
    }
  }
}
''';
      final parsed = parseFlowDsl(src);
      expect(parsed.isValid, isTrue, reason: '${parsed.diagnostics}');
      final graph = parsed.graph!;
      final quota = graph.nodes.firstWhere(
        (n) => n.kind == FlowNodeKind.usageQuota,
      );
      expect(quota.params['direction'], 'goal');
      expect(quota.params['limitMinutes'], 20);
      final counted = countedTargetsFromParams(quota.params);
      expect(counted.map((t) => t.id), contains('com.ichi2.anki'));

      final sig = graph.nodes.firstWhere(
        (n) => n.kind == FlowNodeKind.extensionSignal,
      );
      expect(sig.params['signalId'], 'evening_done');
      expect(sig.params['value'], isTrue);

      final punish = graph.nodes.firstWhere(
        (n) => n.category == FlowNodeCategory.punish,
      );
      expect(punish.params['warnOnly'], isTrue);
      expect(punish.notifyBuddy, isFalse);
      final printed = formatFlowDsl(graph);
      expect(printed, contains('\n    warn\n'));
    });
  });
}
