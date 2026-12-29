import 'package:flutter/material.dart';

import '../../../../adult_screen_weights.dart';
import '../../../../colors.dart';
import '../../../../components/clock_picker.dart';
import '../../../../components/custom_value_slider.dart';
import '../../../../lockin_button.dart';
import '../../../../lockin_chip.dart';
import '../../../../lockin_switch.dart';
import '../../../../type.dart';
import '../../../../weekday_strip.dart';
import '../../calendar_section.dart';
import '../../context_conditions_section.dart';
import '../../context_draft.dart';
import '../../driving_section.dart';
import '../../health_connect_section.dart';
import '../../lychnikon_section.dart';
import '../../minute_label.dart';
import '../../wearable_section.dart';
import '../basic/quota_scope_section.dart';
import '../browser_keyword_mode.dart';
import '../models/basic_rule_model.dart';
import '../models/rule_editor_metadata.dart';
import '../models/rule_flow_node.dart';
import 'flow_node_extra_editors.dart';

/// Real interactive configurators for Detect, Extension, Context, and Logic blocks.
class FlowNodeConditionEditor extends StatefulWidget {
  const FlowNodeConditionEditor({
    super.key,
    required this.node,
    required this.metadata,
    required this.onChanged,
  });

  final FlowNode node;
  final RuleEditorMetadata metadata;
  final ValueChanged<FlowNode> onChanged;

  @override
  State<FlowNodeConditionEditor> createState() =>
      _FlowNodeConditionEditorState();
}

class _FlowNodeConditionEditorState extends State<FlowNodeConditionEditor> {
  final TextEditingController _keywordCtrl = TextEditingController();
  final FocusNode _keywordFocus = FocusNode();

  @override
  void didUpdateWidget(covariant FlowNodeConditionEditor oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (oldWidget.node.id != widget.node.id) {
      _keywordCtrl.clear();
    }
  }

  @override
  void dispose() {
    _keywordCtrl.dispose();
    _keywordFocus.dispose();
    super.dispose();
  }

  FlowNode get node => widget.node;
  RuleEditorMetadata get meta => widget.metadata;

  String _placeSummary(Map<String, Object?> merged) {
    final ids = ((merged['placeIds'] as List?) ?? const [])
        .map((place) => '$place')
        .toSet();
    final names = [
      for (final place in meta.contextPlaces)
        if (ids.contains(place.id)) place.name,
    ];
    final count = ids.length;
    final where = names.isEmpty
        ? '$count ${count == 1 ? 'place' : 'places'}'
        : names.join(', ');
    return switch (merged['locationMode']) {
      'outsideAll' => 'Only away from $where',
      'dwellGoal' => 'Visit ${merged['dwellMinutes'] ?? 30} min at $where',
      _ => 'Only at $where',
    };
  }

  void _emitParams(
    Map<String, Object?> patch, {
    String? summary,
    String? title,
  }) {
    final next = {...node.params, ...patch};
    widget.onChanged(
      node.copyWith(
        params: next,
        summary: summary ?? node.summary,
        title: title ?? node.title,
      ),
    );
  }

  @override
  Widget build(BuildContext context) {
    return switch (node.kind) {
      FlowNodeKind.schedule => _buildSchedule(context),
      FlowNodeKind.usageQuota => _buildQuota(context),
      FlowNodeKind.cooldown => _buildCooldown(context),
      FlowNodeKind.appOrSite => _buildAppOrSite(context),
      FlowNodeKind.screenVision => _buildScreenVision(context),
      FlowNodeKind.keywords => _buildKeywords(context),
      FlowNodeKind.drivingSpeed => _buildDriving(),
      FlowNodeKind.downloadProtection => _buildDownloads(context),
      FlowNodeKind.lychnikon => _buildLychnikon(),
      FlowNodeKind.calendar => _buildCalendar(),
      FlowNodeKind.healthConnect => _buildHealth(),
      FlowNodeKind.wearable => _buildWearable(),
      FlowNodeKind.contextPlace ||
      FlowNodeKind.contextNetwork ||
      FlowNodeKind.contextBluetooth => _buildContext(),
      FlowNodeKind.profile => FlowProfileEditor(
        node: node,
        metadata: meta,
        onChanged: widget.onChanged,
      ),
      FlowNodeKind.extensionSignal => FlowExtensionSignalEditor(
        node: node,
        metadata: meta,
        onChanged: widget.onChanged,
      ),
      FlowNodeKind.repeatHits => FlowRepeatHitsEditor(
        node: node,
        onChanged: widget.onChanged,
      ),
      FlowNodeKind.logicAll ||
      FlowNodeKind.logicAny ||
      FlowNodeKind.logicNot => _buildLogic(context),
      _ => const SizedBox.shrink(),
    };
  }

  List<Map<String, Object?>> _scheduleWindows() {
    final raw = node.params['windows'];
    if (raw is List && raw.isNotEmpty) {
      return [
        for (final item in raw)
          if (item is Map)
            {
              'startMinute': (item['startMinute'] as int?) ?? 21 * 60,
              'endMinute': (item['endMinute'] as int?) ?? 7 * 60,
              'days':
                  ((item['days'] as List?)?.cast<int>() ??
                          const [0, 1, 2, 3, 4, 5, 6])
                      .toList(),
            },
      ];
    }
    final start = (node.params['startMinute'] as int?) ?? 21 * 60;
    final end = (node.params['endMinute'] as int?) ?? 7 * 60;
    final rawDays = (node.params['days'] as List?)?.cast<int>();
    return [
      {
        'startMinute': start,
        'endMinute': end,
        'days': rawDays ?? const [0, 1, 2, 3, 4, 5, 6],
      },
    ];
  }

  Widget _buildSchedule(BuildContext context) {
    final p = LockinPalette.of(context);
    final windows = _scheduleWindows();

    void saveWindows(List<Map<String, Object?>> next) {
      final safe = next.isEmpty ? _scheduleWindows() : next;
      final first = safe.first;
      final s0 = (first['startMinute'] as int?) ?? 21 * 60;
      final e0 = (first['endMinute'] as int?) ?? 7 * 60;
      final d0 =
          ((first['days'] as List?)?.cast<int>() ?? const [0, 1, 2, 3, 4, 5, 6])
              .toList()
            ..sort();
      final dayNote = d0.length == 7 ? '' : ' · ${d0.length}d/wk';
      final summary = safe.length == 1
          ? '${minuteLabel(s0)} – ${minuteLabel(e0)}$dayNote'
          : '${minuteLabel(s0)} – ${minuteLabel(e0)} (+${safe.length - 1} more)';
      _emitParams({
        'startMinute': s0,
        'endMinute': e0,
        'days': d0,
        'windows': safe,
      }, summary: summary);
    }

    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        for (var i = 0; i < windows.length; i++) ...[
          if (i > 0) ...[
            const SizedBox(height: 14),
            Divider(color: p.line, height: 1),
            const SizedBox(height: 12),
          ],
          Row(
            children: [
              Expanded(
                child: _FieldLabel(
                  windows.length == 1 ? 'ACTIVE HOURS' : 'WINDOW ${i + 1}',
                ),
              ),
              if (windows.length > 1)
                InkWell(
                  onTap: () => saveWindows([...windows]..removeAt(i)),
                  child: Icon(Icons.close_rounded, size: 18, color: p.muted),
                ),
            ],
          ),
          const SizedBox(height: 8),
          Row(
            children: [
              Expanded(
                child: _TimePickTile(
                  label: 'From',
                  value: minuteLabel(windows[i]['startMinute'] as int),
                  onTap: () async {
                    final cur = windows[i]['startMinute'] as int;
                    final picked = await pickClock(context, cur);
                    if (picked != null) {
                      final updated = [...windows];
                      updated[i] = {...updated[i], 'startMinute': picked};
                      saveWindows(updated);
                    }
                  },
                ),
              ),
              const SizedBox(width: 10),
              Expanded(
                child: _TimePickTile(
                  label: 'Until',
                  value: minuteLabel(windows[i]['endMinute'] as int),
                  onTap: () async {
                    final cur = windows[i]['endMinute'] as int;
                    final picked = await pickClock(context, cur);
                    if (picked != null) {
                      final updated = [...windows];
                      updated[i] = {...updated[i], 'endMinute': picked};
                      saveWindows(updated);
                    }
                  },
                ),
              ),
            ],
          ),
          const SizedBox(height: 10),
          WeekdayStrip(
            selected: ((windows[i]['days'] as List).cast<int>()).toSet(),
            onToggle: (day) {
              final cur = ((windows[i]['days'] as List).cast<int>()).toSet();
              if (cur.contains(day) && cur.length > 1) {
                cur.remove(day);
              } else {
                cur.add(day);
              }
              final updated = [...windows];
              updated[i] = {...updated[i], 'days': cur.toList()..sort()};
              saveWindows(updated);
            },
          ),
        ],
        const SizedBox(height: 12),
        SizedBox(
          width: double.infinity,
          child: LockinButton(
            label: '+ Add Time Window',
            kind: LockinButtonKind.secondary,
            onPressed: () => saveWindows([
              ...windows,
              {
                'startMinute': 9 * 60,
                'endMinute': 17 * 60,
                'days': const [0, 1, 2, 3, 4],
              },
            ]),
          ),
        ),
        const SizedBox(height: 8),
        Text(
          'Matches during any listed schedule window.',
          style: LockinType.small(p),
        ),
      ],
    );
  }

  Widget _buildQuota(BuildContext context) {
    final limit = (node.params['limitMinutes'] as int?) ?? 30;
    final metric = (node.params['metric'] as String?) ?? 'minutes';
    final window = (node.params['window'] as String?) ?? 'day';
    final rolling = (node.params['rollingMinutes'] as int?) ?? 60;
    final goal = node.params['direction'] == 'goal';
    final counted = countedTargetsFromParams(node.params);
    final blocked = targetMetaFromParams(
      node.params,
      fallbackLabels: node.targets,
    );

    void emitQuota({
      required bool isGoal,
      required String nextMetric,
      required int nextLimit,
      required String nextWindow,
      required int nextRolling,
      required bool nextPerApp,
      required bool nextCountMedia,
      required List<BasicTargetItem> nextCounted,
    }) {
      final effectiveMetric = isGoal ? 'minutes' : nextMetric;
      _emitParams(
        {
          'limitMinutes': nextLimit,
          'metric': effectiveMetric,
          'window': nextWindow,
          'rollingMinutes': nextRolling,
          'direction': isGoal ? 'goal' : 'limit',
          'perApp': nextPerApp,
          'countMedia': nextCountMedia,
          ...countedTargetParams(nextCounted),
        },
        summary: BasicRuleModel(
          whenKind: isGoal ? BasicWhenKind.goal : BasicWhenKind.limit,
          limitMinutes: nextLimit,
          quotaMetric: effectiveMetric,
          quotaWindow: nextWindow,
          rollingMinutes: nextRolling,
          countedTargets: nextCounted,
        ).quotaNodeSummary,
      );
    }

    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        _buildTargetPickerSection(context, label: 'MONITORED APPS & SITES'),
        const SizedBox(height: 16),
        _FieldLabel('QUOTA MODE'),
        const SizedBox(height: 8),
        Wrap(
          spacing: 8,
          runSpacing: 8,
          children: [
            LockinChip(
              label: 'Limit (after use)',
              selected: !goal,
              onTap: () => emitQuota(
                isGoal: false,
                nextMetric: metric,
                nextLimit: limit,
                nextWindow: window,
                nextRolling: rolling,
                nextPerApp: node.params['perApp'] == true,
                nextCountMedia: node.params['countMedia'] == true,
                nextCounted: counted,
              ),
            ),
            LockinChip(
              label: 'Goal (until earned)',
              selected: goal,
              onTap: () => emitQuota(
                isGoal: true,
                nextMetric: 'minutes',
                nextLimit: limit,
                nextWindow: window,
                nextRolling: rolling,
                nextPerApp: node.params['perApp'] == true,
                nextCountMedia: node.params['countMedia'] == true,
                nextCounted: counted,
              ),
            ),
          ],
        ),
        const SizedBox(height: 14),
        QuotaScopeSection(
          goal: goal,
          metric: metric,
          limitMinutes: limit,
          window: window,
          rollingMinutes: rolling,
          perApp: node.params['perApp'] == true,
          countMedia: node.params['countMedia'] == true,
          counted: counted,
          blocked: blocked,
          everythingMode: node.params['everythingMode'] == true,
          showCountMediaToggle: true,
          onPickCounted: meta.onPickTargets,
          onChanged: (next) => emitQuota(
            isGoal: goal,
            nextMetric: next.metric,
            nextLimit: next.limitMinutes,
            nextWindow: next.window,
            nextRolling: next.rollingMinutes,
            nextPerApp: next.perApp,
            nextCountMedia: next.countMedia,
            nextCounted: next.counted,
          ),
        ),
      ],
    );
  }

  Widget _buildCooldown(BuildContext context) {
    final useMin = (node.params['useMinutes'] as int?) ?? 20;
    final restMin = (node.params['restMinutes'] as int?) ?? 10;

    void save(int u, int r) {
      _emitParams(
        {'useMinutes': u, 'restMinutes': r},
        summary:
            '${formatMinutesShort(r)} rest after ${formatMinutesShort(u)} use',
      );
    }

    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        CustomValueSlider(
          title: 'Allow continuous use',
          values: const [2, 5, 10, 15, 20, 30, 45, 60, 90, 120],
          selected: useMin,
          label: formatMinutesShort,
          unit: 'min',
          minCustom: 1,
          maxCustom: 720,
          onChanged: (m) => save(m, restMin),
        ),
        const SizedBox(height: 12),
        CustomValueSlider(
          title: 'Then enforce break',
          values: const [2, 5, 10, 15, 20, 30, 45, 60, 90, 120, 180],
          selected: restMin,
          label: formatMinutesShort,
          unit: 'min',
          minCustom: 1,
          maxCustom: 1440,
          onChanged: (m) => save(useMin, m),
        ),
      ],
    );
  }

  Widget _buildAppOrSite(BuildContext context) {
    final p = LockinPalette.of(context);
    final everything = (node.params['everythingMode'] as bool?) ?? false;
    final items = targetMetaFromParams(
      node.params,
      fallbackLabels: node.targets,
    );
    final matchedPacks =
        <
          ({
            BasicTargetItem target,
            int index,
            String extId,
            String name,
            List<({String key, String label})> surfaces,
          })
        >[];
    for (var i = 0; i < items.length; i++) {
      final pack = meta.packForTarget(
        extensionId: items[i].extensionId,
        appId: items[i].id,
      );
      if (pack != null && pack.surfaces.isNotEmpty) {
        matchedPacks.add((
          target: items[i],
          index: i,
          extId: pack.extensionId,
          name: pack.displayName.isNotEmpty ? pack.displayName : items[i].label,
          surfaces: [
            for (final s in pack.surfaces) (key: s.key, label: s.label),
          ],
        ));
      }
    }

    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        _buildTargetPickerSection(
          context,
          label: 'DETECTED APPS, SITES & LISTS',
        ),
        const SizedBox(height: 14),
        Container(
          padding: const EdgeInsets.symmetric(horizontal: 14, vertical: 10),
          decoration: BoxDecoration(
            color: p.surfaceHigh.withValues(alpha: 0.45),
            borderRadius: BorderRadius.circular(14),
            border: Border.all(color: p.line),
          ),
          child: Row(
            children: [
              Expanded(
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Text('Match Every App', style: LockinType.body(p)),
                    Text(
                      'Triggers on any app except Lock-In & Settings',
                      style: LockinType.small(p),
                    ),
                  ],
                ),
              ),
              LockinSwitch(
                value: everything,
                onChanged: (v) => _emitParams(
                  {'everythingMode': v},
                  title: v
                      ? 'Every App'
                      : (node.targets.isEmpty
                            ? 'App or Website'
                            : node.targets.join(', ')),
                  summary: v
                      ? 'Any app opened'
                      : (node.targets.isEmpty
                            ? 'Pick apps or sites'
                            : 'Opened or active'),
                ),
              ),
            ],
          ),
        ),
        for (final entry in matchedPacks) ...[
          const SizedBox(height: 16),
          _FieldLabel('${entry.name.toUpperCase()} IN-APP SURFACES'),
          const SizedBox(height: 8),
          Wrap(
            spacing: 8,
            runSpacing: 8,
            children: [
              for (final s in entry.surfaces)
                LockinChip(
                  label: s.label,
                  selected:
                      entry.target.selectedSurfaces.contains(s.key) ||
                      entry.target.selectedSurfaces.contains(s.label) ||
                      node.surfaces.contains(s.label) ||
                      node.surfaces.contains(s.key),
                  onTap: () {
                    final curSurfs = {...entry.target.selectedSurfaces};
                    if (curSurfs.contains(s.key) ||
                        curSurfs.contains(s.label)) {
                      curSurfs
                        ..remove(s.key)
                        ..remove(s.label);
                    } else {
                      curSurfs.add(s.key);
                    }
                    final nextItems = [...items];
                    nextItems[entry.index] = entry.target.copyWith(
                      extensionId: entry.extId,
                      selectedSurfaces: curSurfs.toList(),
                      inAppBlocking: curSurfs.isNotEmpty,
                    );
                    final allSurfs = [
                      for (final it in nextItems) ...it.selectedSurfaces,
                    ];
                    widget.onChanged(
                      node.copyWith(
                        surfaces: allSurfs,
                        params: {
                          ...node.params,
                          ...targetMetaParams(nextItems),
                        },
                        summary: allSurfs.isEmpty
                            ? 'Opened or active'
                            : 'Surfaces: ${allSurfs.join(', ')}',
                      ),
                    );
                  },
                ),
            ],
          ),
        ],
      ],
    );
  }

  Widget _buildTargetPickerSection(
    BuildContext context, {
    required String label,
  }) {
    final p = LockinPalette.of(context);
    final items = targetMetaFromParams(
      node.params,
      fallbackLabels: node.targets,
    );

    String targetNodeTitle(List<String> labels) {
      if (labels.isNotEmpty) return labels.join(', ');
      if (node.kind == FlowNodeKind.usageQuota) {
        return node.params['direction'] == 'goal' ? 'Goal' : 'Usage Quota';
      }
      return 'Select Trigger';
    }

    String targetNodeSummary(List<String> labels, List<String> surfs) {
      if (node.kind == FlowNodeKind.usageQuota) return node.summary;
      if (labels.isEmpty) return 'Tap to pick apps or sites';
      return surfs.isEmpty
          ? 'Opened or active'
          : 'Surfaces: ${surfs.join(', ')}';
    }

    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        _FieldLabel(label),
        const SizedBox(height: 8),
        if (items.isNotEmpty) ...[
          Wrap(
            spacing: 8,
            runSpacing: 8,
            children: [
              for (var i = 0; i < items.length; i++)
                _RemovableTag(
                  label: items[i].label,
                  onRemove: () {
                    final next = [...items]..removeAt(i);
                    final nextLabels = [for (final t in next) t.label];
                    final nextSurfs = [
                      for (final t in next) ...t.selectedSurfaces,
                    ];
                    widget.onChanged(
                      node.copyWith(
                        targets: nextLabels,
                        surfaces: nextSurfs,
                        params: {...node.params, ...targetMetaParams(next)},
                        title: targetNodeTitle(nextLabels),
                        summary: targetNodeSummary(nextLabels, nextSurfs),
                      ),
                    );
                  },
                ),
            ],
          ),
          const SizedBox(height: 10),
        ] else ...[
          Text(
            'No apps, websites, or site lists selected yet.',
            style: LockinType.small(p),
          ),
          const SizedBox(height: 10),
        ],
        if (meta.onPickTargets != null)
          SizedBox(
            width: double.infinity,
            child: LockinButton(
              label: items.isEmpty
                  ? 'Pick Apps, Sites or Lists'
                  : 'Edit Targets (${items.length})',
              kind: LockinButtonKind.secondary,
              onPressed: () async {
                final picked = await meta.onPickTargets!(items);
                if (picked == null) return;
                final labels = [for (final t in picked) t.label];
                final surfs = [for (final t in picked) ...t.selectedSurfaces];
                widget.onChanged(
                  node.copyWith(
                    targets: labels,
                    surfaces: surfs,
                    params: {...node.params, ...targetMetaParams(picked)},
                    title: targetNodeTitle(labels),
                    summary: targetNodeSummary(labels, surfs),
                  ),
                );
              },
            ),
          ),
      ],
    );
  }

  Widget _buildScreenVision(BuildContext context) {
    final p = LockinPalette.of(context);
    final selected =
        ((node.params['categories'] as List?)?.cast<String>() ?? ['adult'])
            .toSet();
    final sampleMs = (node.params['sampleIntervalMs'] as int?) ?? 0;
    final settleMs = (node.params['settleMs'] as int?) ?? 200;
    final falconsLine = (node.params['falconsLine'] as num?)?.toDouble();
    final fiveClassLine = (node.params['fiveClassLine'] as num?)?.toDouble();
    final weights = AdultScreenWeights.fromWire(meta.visionPrecision);
    final choices = [
      ('adult', 'Adult content'),
      for (final vc in meta.viceCategories)
        if (vc.id != 'adult') (vc.id, vc.displayName),
    ];

    void save({
      Set<String>? cats,
      int? sample,
      int? settle,
      double? falcons,
      bool clearFalcons = false,
      double? fiveClass,
      bool clearFiveClass = false,
    }) {
      final c = cats ?? selected;
      final s = sample ?? sampleMs;
      final st = settle ?? settleMs;
      final fl = clearFalcons ? null : (falcons ?? falconsLine);
      final fc = clearFiveClass ? null : (fiveClass ?? fiveClassLine);
      final label = c.isEmpty ? 'Adult' : c.join(', ');
      final cadence = s > 0 ? ' · ${(s / 1000).round()}s check' : '';
      _emitParams({
        'categories': c.toList(),
        'sampleIntervalMs': s,
        'settleMs': st,
        'falconsLine': fl,
        'fiveClassLine': fc,
      }, summary: '$label$cadence');
    }

    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        if (weights != null && selected.contains('adult')) ...[
          Text(
            'Confirmation weights · ${weights.label}',
            style: LockinType.small(p).copyWith(color: p.accent),
          ),
          const SizedBox(height: 10),
        ],
        _FieldLabel('DETECT CATEGORIES'),
        const SizedBox(height: 8),
        Wrap(
          spacing: 8,
          runSpacing: 8,
          children: [
            for (final c in choices)
              LockinChip(
                label: c.$2,
                selected: selected.contains(c.$1),
                onTap: () {
                  final next = {...selected};
                  if (next.contains(c.$1) && next.length > 1) {
                    next.remove(c.$1);
                  } else {
                    next.add(c.$1);
                  }
                  save(cats: next);
                },
              ),
          ],
        ),
        if (selected.contains('adult')) ...[
          const SizedBox(height: 16),
          _FieldLabel('DETECTION THRESHOLDS'),
          const SizedBox(height: 6),
          Text(
            'Lower thresholds make ordinary matches easier. '
            'Freepik only runs when Marqo scores at least 35%. '
            'Freepik High can also confirm a Marqo match. Strong explicit '
            'and drawn-content matches use fixed thresholds.',
            style: LockinType.small(p),
          ),
          const SizedBox(height: 8),
          _visionCutoff(
            title: 'Marqo NSFW',
            categoryId: 'adult',
            cutoff: falconsLine,
            standard: 50,
            presets: const [35, 40, 50, 65, 80],
            minCustom: 35,
            onChanged: (pct) => save(falcons: pct / 100.0),
            onReset: () => save(clearFalcons: true),
          ),
          const SizedBox(height: 12),
          _visionCutoff(
            title: 'Freepik High',
            categoryId: 'five',
            cutoff: fiveClassLine,
            standard: 50,
            presets: const [40, 50, 65, 80, 90],
            minCustom: 10,
            onChanged: (pct) => save(fiveClass: pct / 100.0),
            onReset: () => save(clearFiveClass: true),
          ),
          const SizedBox(height: 8),
          Text(
            'One threshold pair is used per app. An app-specific Screen '
            'Check takes precedence over a general one.',
            style: LockinType.small(p),
          ),
        ],
        const SizedBox(height: 16),
        CustomValueSlider(
          title: 'Screen sample cadence',
          values: const [0, 3000, 5000, 10000, 15000, 30000, 60000],
          selected: sampleMs,
          label: (ms) => ms == 0 ? 'Default' : '${(ms / 1000).round()}s',
          unit: 'ms',
          minCustom: 0,
          maxCustom: 120000,
          onChanged: (ms) => save(sample: ms),
        ),
        const SizedBox(height: 12),
        CustomValueSlider(
          title: 'Settle wait after scroll',
          values: const [100, 200, 350, 500, 800, 1200],
          selected: settleMs,
          label: (ms) => '${ms}ms',
          unit: 'ms',
          minCustom: 50,
          maxCustom: 3000,
          onChanged: (ms) => save(settle: ms),
        ),
      ],
    );
  }

  Widget _visionCutoff({
    required String title,
    required String categoryId,
    required double? cutoff,
    required int standard,
    required List<int> presets,
    required int minCustom,
    required ValueChanged<int> onChanged,
    required VoidCallback onReset,
  }) {
    final inherited = meta.viceCategories
        .where((cat) => cat.id == categoryId)
        .firstOrNull;
    final inheritedPercent = (inherited?.defaultCutoff ?? standard / 100) * 100;
    final validDefault =
        inheritedPercent.isFinite &&
        inheritedPercent >= 0 &&
        inheritedPercent <= 100;
    final varies = inherited?.cutoffVariesByApp ?? false;
    final defaultPercent = !varies && validDefault
        ? inheritedPercent
        : standard.toDouble();
    final percent = cutoff != null && cutoff.isFinite ? cutoff * 100 : null;
    final selected = percent?.clamp(0, 100).round() ?? defaultPercent.round();
    String format(double value) =>
        '${value.toStringAsFixed(2).replaceFirst(RegExp(r'\.?0+$'), '')}%';
    final label = cutoff == null
        ? (varies
              ? 'Default · By app'
              : validDefault
              ? 'Default · ${format(defaultPercent)}'
              : 'Invalid category default')
        : percent == null || percent < 0 || percent > 100
        ? 'Invalid threshold'
        : format(percent);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        CustomValueSlider(
          title: title,
          values: presets,
          selected: selected,
          label: (value) => '$value%',
          selectedLabel: label,
          showCustomBadge: cutoff != null,
          unit: '%',
          minCustom: minCustom,
          maxCustom: 95,
          onChanged: onChanged,
        ),
        if (cutoff != null)
          TextButton(
            key: ValueKey('vision-default-$categoryId'),
            onPressed: onReset,
            child: const Text('Use Default'),
          ),
      ],
    );
  }

  void _addKeyword() {
    final words =
        (node.params['keywords'] as List?)?.cast<String>().toList() ??
        <String>[];
    final trimmed = _keywordCtrl.text.trim();
    if (trimmed.isNotEmpty && !words.contains(trimmed)) {
      _keywordCtrl.clear();
      final next = [...words, trimmed];
      _emitParams(
        {'keywords': next},
        summary: next.length <= 3 ? next.join(', ') : '${next.length} keywords',
      );
    }
    _keywordFocus.requestFocus();
  }

  Widget _buildKeywords(BuildContext context) {
    final p = LockinPalette.of(context);
    final words =
        (node.params['keywords'] as List?)?.cast<String>().toList() ??
        <String>[];
    final scanScope =
        (node.params['scanScope'] as String?) ?? 'allExceptExempt';
    final scanPackages =
        (node.params['scanPackages'] as List?)?.cast<String>() ?? const [];
    final exemptPackages =
        (node.params['exemptPackages'] as List?)?.cast<String>() ?? const [];

    void save(List<String> next) {
      _emitParams(
        {'keywords': next},
        summary: next.isEmpty
            ? 'No keywords yet'
            : (next.length <= 3 ? next.join(', ') : '${next.length} keywords'),
      );
    }

    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        _FieldLabel('MATCHED KEYWORDS'),
        const SizedBox(height: 8),
        Row(
          children: [
            Expanded(
              child: TextField(
                controller: _keywordCtrl,
                focusNode: _keywordFocus,
                textInputAction: TextInputAction.done,
                style: LockinType.body(p),
                decoration: InputDecoration(
                  hintText: 'Add word or phrase...',
                  hintStyle: LockinType.body(p).copyWith(color: p.faint),
                  filled: true,
                  fillColor: p.surfaceHigh.withValues(alpha: 0.45),
                  border: OutlineInputBorder(
                    borderRadius: BorderRadius.circular(12),
                    borderSide: BorderSide(color: p.line),
                  ),
                ),
                onEditingComplete: _addKeyword,
              ),
            ),
            const SizedBox(width: 8),
            TextFieldTapRegion(
              child: LockinButton(
                label: 'Add',
                kind: LockinButtonKind.secondary,
                onPressed: _addKeyword,
              ),
            ),
          ],
        ),
        if (words.isNotEmpty) ...[
          const SizedBox(height: 10),
          Wrap(
            spacing: 8,
            runSpacing: 8,
            children: [
              for (final w in words)
                _RemovableTag(
                  label: w,
                  onRemove: () => save([...words]..remove(w)),
                ),
            ],
          ),
        ],
        const SizedBox(height: 16),
        BrowserKeywordMode(
          smartFilter: node.smartFilter,
          onChanged: (smart) {
            final params = {...node.params}..remove('browserEnforcement');
            if (smart) params['browserEnforcement'] = 'smart_filter';
            widget.onChanged(node.copyWith(params: params));
          },
        ),
        const SizedBox(height: 16),
        _FieldLabel('SCAN SCOPE'),
        const SizedBox(height: 8),
        Wrap(
          spacing: 8,
          runSpacing: 8,
          children: [
            LockinChip(
              label: 'All apps (except exempt)',
              selected: scanScope == 'allExceptExempt',
              onTap: () => _emitParams({'scanScope': 'allExceptExempt'}),
            ),
            LockinChip(
              label: 'Browsers only',
              selected: scanScope == 'browsersOnly',
              onTap: () => _emitParams({'scanScope': 'browsersOnly'}),
            ),
            LockinChip(
              label: 'Only selected apps',
              selected: scanScope == 'onlyListed',
              onTap: () => _emitParams({'scanScope': 'onlyListed'}),
            ),
          ],
        ),
        if (meta.onPickTargets != null) ...[
          const SizedBox(height: 10),
          SizedBox(
            width: double.infinity,
            child: LockinButton(
              label: scanScope == 'onlyListed'
                  ? 'Pick Scanned Apps (${scanPackages.length})'
                  : 'Pick Exempt Apps (${exemptPackages.length})',
              kind: LockinButtonKind.secondary,
              onPressed: () async {
                final curIds = scanScope == 'onlyListed'
                    ? scanPackages
                    : exemptPackages;
                final picked = await meta.onPickTargets!([
                  for (final id in curIds) BasicTargetItem(id: id, label: id),
                ]);
                if (picked == null) return;
                final nextIds = [for (final t in picked) t.id];
                _emitParams(
                  scanScope == 'onlyListed'
                      ? {'scanPackages': nextIds}
                      : {'exemptPackages': nextIds},
                );
              },
            ),
          ),
        ],
      ],
    );
  }

  Widget _buildDriving() {
    final warnHoldS = node.params['warnHoldS'] as int?;
    final punishHoldS = (node.params['punishHoldS'] as int?) ?? 15;
    final useCap = (node.params['useCap'] as bool?) ?? true;
    final useLimit = (node.params['useLimit'] as bool?) ?? true;
    final failClosed = (node.params['failClosed'] as bool?) ?? false;

    void save({
      int? warn,
      bool clearWarn = false,
      int? punish,
      bool clearPunish = false,
      bool? cap,
      bool? lim,
      bool? fc,
    }) {
      final w = clearWarn ? null : (warn ?? warnHoldS);
      final pu = clearPunish ? null : (punish ?? punishHoldS);
      final c = cap ?? useCap;
      final l = lim ?? useLimit;
      final f = fc ?? failClosed;
      final parts = <String>[
        if (l) 'road limit',
        if (c) 'speed cap',
        if (pu != null) '${pu}s',
      ];
      _emitParams({
        'warnHoldS': w,
        'punishHoldS': pu,
        'useCap': c,
        'useLimit': l,
        'failClosed': f,
      }, summary: parts.isEmpty ? 'Configured' : 'Over ${parts.join(' · ')}');
    }

    return DrivingSection(
      warnHoldS: warnHoldS,
      punishHoldS: punishHoldS,
      useCap: useCap,
      useLimit: useLimit,
      failClosed: failClosed,
      onWarnHoldChanged: (v) => save(warn: v, clearWarn: v == null),
      onPunishHoldChanged: (v) => save(punish: v, clearPunish: v == null),
      onUseCapChanged: (v) => save(cap: v),
      onUseLimitChanged: (v) => save(lim: v),
      onFailClosedChanged: (v) => save(fc: v),
    );
  }

  Widget _buildDownloads(BuildContext context) {
    final p = LockinPalette.of(context);
    final risky = (node.params['riskyPresent'] as bool?) ?? true;
    final unreviewedMin = (node.params['unreviewedMin'] as int?) ?? 1;
    final failClosed = (node.params['failClosed'] as bool?) ?? false;

    void save(bool r, int u, bool fc) {
      final parts = <String>[
        if (r) 'Flagged/risky file',
        if (u > 0) '≥ $u unreviewed',
      ];
      _emitParams({
        'riskyPresent': r,
        'unreviewedMin': u,
        'failClosed': fc,
      }, summary: parts.isEmpty ? 'Watcher active' : parts.join(' · '));
    }

    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        _ToggleRow(
          title: 'Trigger on Risky / Flagged File',
          subtitle: 'Activates immediately when a risky download is detected',
          value: risky,
          onChanged: (v) => save(v, unreviewedMin, failClosed),
        ),
        const SizedBox(height: 12),
        CustomValueSlider(
          title: 'Unreviewed files threshold',
          values: const [0, 1, 2, 3, 5, 10, 20],
          selected: unreviewedMin,
          label: (c) => c == 0 ? 'Off' : '≥ $c',
          unit: 'files',
          minCustom: 0,
          maxCustom: 100,
          onChanged: (c) => save(risky, c, failClosed),
        ),
        const SizedBox(height: 12),
        _ToggleRow(
          title: 'Fail Closed if Watcher Offline',
          subtitle: 'Treat missing download watcher status as triggered',
          value: failClosed,
          onChanged: (v) => save(risky, unreviewedMin, v),
        ),
        const SizedBox(height: 6),
        Text(
          'Watches Android Downloads & MediaStore via Download Protection.',
          style: LockinType.small(p),
        ),
      ],
    );
  }

  Widget _buildLychnikon() {
    final routines =
        ((node.params['routines'] as List?)?.cast<String>() ?? ['morning'])
            .toSet();
    final rawMode = node.params['matchMode'] as String?;
    final penaltyEnabled = (node.params['penaltyEnabled'] as bool?) ?? false;
    final mode = switch (rawMode) {
      'missed' => LychnikonMatchMode.missedOnly,
      'both' => LychnikonMatchMode.both,
      'incomplete' => LychnikonMatchMode.incompleteOnly,
      _ =>
        penaltyEnabled
            ? LychnikonMatchMode.both
            : LychnikonMatchMode.incompleteOnly,
    };
    final penaltyDays = ((node.params['penaltyDays'] as int?) ?? 1).clamp(
      1,
      14,
    );
    final failClosed = (node.params['failClosed'] as bool?) ?? false;

    void save(Set<String> r, LychnikonMatchMode m, int pd, bool fc) {
      final names = [
        for (final cat in lychnikonRoutinesCatalog)
          if (r.contains(cat.id)) cat.label,
      ];
      final modeStr = switch (m) {
        LychnikonMatchMode.missedOnly => 'missed',
        LychnikonMatchMode.both => 'both',
        LychnikonMatchMode.incompleteOnly => 'incomplete',
      };
      final pe = m != LychnikonMatchMode.incompleteOnly;
      final summary = names.isEmpty
          ? 'No routine selected'
          : switch (m) {
              LychnikonMatchMode.missedOnly =>
                '${names.join(', ')} · Missed (${pd}d)',
              LychnikonMatchMode.both =>
                '${names.join(', ')} incomplete or missed (${pd}d)',
              LychnikonMatchMode.incompleteOnly =>
                '${names.join(', ')} incomplete',
            };
      _emitParams({
        'routines': r.toList(),
        'matchMode': modeStr,
        'penaltyEnabled': pe,
        'penaltyDays': pd,
        'failClosed': fc,
      }, summary: summary);
    }

    return LychnikonSection(
      routines: routines,
      matchMode: mode,
      penaltyEnabled: mode != LychnikonMatchMode.incompleteOnly,
      penaltyDays: penaltyDays,
      failClosed: failClosed,
      onRoutinesChanged: (next) => save(next, mode, penaltyDays, failClosed),
      onMatchModeChanged: (nextMode) =>
          save(routines, nextMode, penaltyDays, failClosed),
      onPenaltyEnabledChanged: (v) => save(
        routines,
        v ? LychnikonMatchMode.both : LychnikonMatchMode.incompleteOnly,
        penaltyDays,
        failClosed,
      ),
      onPenaltyDaysChanged: (v) => save(routines, mode, v, failClosed),
      onFailClosedChanged: (v) => save(routines, mode, penaltyDays, v),
    );
  }

  Widget _buildCalendar() {
    final gap = node.params['gapMinutes'] as int?;
    final unlogged = node.params['unloggedMinutes'] as int?;
    final failClosed = (node.params['failClosed'] as bool?) ?? false;

    void save({
      int? g,
      bool clearG = false,
      int? u,
      bool clearU = false,
      bool? fc,
    }) {
      final ng = clearG ? null : (g ?? gap);
      final nu = clearU ? null : (u ?? unlogged);
      final nf = fc ?? failClosed;
      final parts = <String>[
        if (ng != null) 'Gap ≥ ${ng}m',
        if (nu != null) 'Unlogged ≥ ${nu}m',
      ];
      _emitParams(
        {'gapMinutes': ng, 'unloggedMinutes': nu, 'failClosed': nf},
        summary: parts.isEmpty ? 'Set calendar thresholds' : parts.join(' · '),
      );
    }

    return CalendarSection(
      gapMinutes: gap,
      unloggedMinutes: unlogged,
      failClosed: failClosed,
      onOpenSettings: meta.onOpenCalendar,
      onGapMinutesChanged: (v) => save(g: v, clearG: v == null),
      onUnloggedMinutesChanged: (v) => save(u: v, clearU: v == null),
      onFailClosedChanged: (v) => save(fc: v),
    );
  }

  Widget _buildHealth() {
    final maxDays = node.params['maxDaysSinceWorkout'] as int?;
    final failClosed = (node.params['failClosed'] as bool?) ?? false;
    final rawChecks =
        (node.params['calorieChecks'] as List?)?.cast<Map<String, Object?>>() ??
        const [];
    final checks = [
      for (final m in rawChecks)
        CalorieRangeCheck(
          metric: (m['metric'] as String?) ?? 'active',
          windowDays: (m['windowDays'] as int?) ?? 1,
          minKcal: m['minKcal'] as int?,
          maxKcal: m['maxKcal'] as int?,
        ),
    ];

    void save(List<CalorieRangeCheck> ch, int? md, bool fc) {
      final parts = <String>[
        if (md != null) 'No workout > ${md}d',
        if (ch.isNotEmpty) '${ch.length} calorie checks',
      ];
      _emitParams({
        'calorieChecks': [
          for (final c in ch)
            {
              'metric': c.metric,
              'windowDays': c.windowDays,
              'minKcal': c.minKcal,
              'maxKcal': c.maxKcal,
            },
        ],
        'maxDaysSinceWorkout': md,
        'failClosed': fc,
      }, summary: parts.isEmpty ? 'Set fitness thresholds' : parts.join(' · '));
    }

    return HealthConnectSection(
      checks: checks,
      maxDaysSinceWorkout: maxDays,
      failClosed: failClosed,
      onRequestAccess: meta.onRequestHealthAccess,
      onChecksChanged: (next) => save(next, maxDays, failClosed),
      onMaxDaysChanged: (v) => save(checks, v, failClosed),
      onFailClosedChanged: (v) => save(checks, maxDays, v),
    );
  }

  Widget _buildWearable() {
    final window = (node.params['windowMinutes'] as int?) ?? 60;
    final minBpm = node.params['minBpm'] as int?;
    final failClosed = (node.params['failClosed'] as bool?) ?? false;

    void save(int w, int? bpm, bool fc) {
      _emitParams({
        'windowMinutes': w,
        'minBpm': bpm,
        'failClosed': fc,
      }, summary: bpm == null ? 'Set HR threshold' : 'HR < $bpm BPM (${w}m)');
    }

    return WearableSection(
      windowMinutes: window,
      minBpm: minBpm,
      failClosed: failClosed,
      onWindowMinutesChanged: (v) => save(v, minBpm, failClosed),
      onMinBpmChanged: (v) => save(window, v, failClosed),
      onFailClosedChanged: (v) => save(window, minBpm, v),
    );
  }

  Widget _buildContext() {
    final placeIds =
        ((node.params['placeIds'] as List?)?.cast<String>() ?? const [])
            .toSet();
    final netIds =
        ((node.params['networkIds'] as List?)?.cast<String>() ?? const [])
            .toSet();
    final btIds =
        ((node.params['deviceIds'] as List?)?.cast<String>() ?? const [])
            .toSet();
    final locMode = switch (node.params['locationMode']) {
      'outsideAll' => LocationRuleMode.outsideAll,
      'dwellGoal' => LocationRuleMode.dwellGoal,
      _ => LocationRuleMode.insideAny,
    };
    final dwell = (node.params['dwellMinutes'] as int?) ?? 30;
    final unknownWifi = (node.params['includeUnknownWifi'] as bool?) ?? false;
    final offline = (node.params['includeOffline'] as bool?) ?? false;
    final netMode = node.params['networkMode'] == 'notOnAny'
        ? NetworkRuleMode.notOnAny
        : NetworkRuleMode.onAny;
    final btMode = node.params['bluetoothMode'] == 'connectedAny'
        ? BluetoothRuleMode.connectedAny
        : BluetoothRuleMode.disconnectedAll;

    final showLoc = node.kind == FlowNodeKind.contextPlace;
    final showNet = node.kind == FlowNodeKind.contextNetwork;
    final showBt = node.kind == FlowNodeKind.contextBluetooth;

    void emit(Map<String, Object?> patch) {
      final merged = {...node.params, ...patch};
      final pCount = ((merged['placeIds'] as List?) ?? const []).length;
      final nCount = ((merged['networkIds'] as List?) ?? const []).length;
      final bCount = ((merged['deviceIds'] as List?) ?? const []).length;
      final parts = <String>[
        if (showLoc && pCount > 0) _placeSummary(merged),
        if (showNet && nCount > 0)
          '${merged['networkMode'] == 'notOnAny' ? 'Not on' : 'On'} $nCount ${nCount == 1 ? 'network' : 'networks'}',
        if (showNet && merged['includeUnknownWifi'] == true) 'Unknown Wi-Fi',
        if (showNet && merged['includeOffline'] == true) 'Offline',
        if (showBt && bCount > 0)
          '${merged['bluetoothMode'] == 'connectedAny' ? 'Connected' : 'Disconnected'} · $bCount BT',
      ];
      _emitParams(
        patch,
        summary: parts.isEmpty ? 'Configure condition' : parts.join(' · '),
      );
    }

    return ContextConditionsSection(
      showLocation: showLoc,
      showNetwork: showNet,
      showBluetooth: showBt,
      places: meta.contextPlaces,
      selectedPlaceIds: placeIds,
      locationMode: locMode,
      locationDwellMinutes: dwell,
      locationFailClosed: (node.params['locationFailClosed'] as bool?) ?? false,
      onPlaceIdsChanged: (v) => emit({'placeIds': v.toList()}),
      onLocationModeChanged: (v) => emit({
        'locationMode': switch (v) {
          LocationRuleMode.outsideAll => 'outsideAll',
          LocationRuleMode.dwellGoal => 'dwellGoal',
          LocationRuleMode.insideAny => 'insideAny',
        },
        if (placeIds.isEmpty && meta.contextPlaces.length == 1)
          'placeIds': [meta.contextPlaces.single.id],
      }),
      onLocationDwellMinutesChanged: (v) => emit({'dwellMinutes': v}),
      onLocationFailClosedChanged: (v) => emit({'locationFailClosed': v}),
      onManagePlaces: meta.onManagePlaces,
      networks: meta.contextNetworks,
      selectedNetworkIds: netIds,
      networkIncludeUnknownWifi: unknownWifi,
      networkIncludeOffline: offline,
      networkMode: netMode,
      networkFailClosed: (node.params['networkFailClosed'] as bool?) ?? false,
      onNetworkIdsChanged: (v) => emit({'networkIds': v.toList()}),
      onNetworkUnknownWifiChanged: (v) => emit({'includeUnknownWifi': v}),
      onNetworkOfflineChanged: (v) => emit({'includeOffline': v}),
      onNetworkModeChanged: (v) => emit({
        'networkMode': v == NetworkRuleMode.notOnAny ? 'notOnAny' : 'onAny',
      }),
      onNetworkFailClosedChanged: (v) => emit({'networkFailClosed': v}),
      onAddNetwork: meta.onPickNetwork,
      bluetoothDevices: meta.contextBluetooth,
      selectedBluetoothIds: btIds,
      bluetoothMode: btMode,
      bluetoothFailClosed:
          (node.params['bluetoothFailClosed'] as bool?) ?? true,
      onBluetoothIdsChanged: (v) => emit({'deviceIds': v.toList()}),
      onBluetoothModeChanged: (v) => emit({
        'bluetoothMode': v == BluetoothRuleMode.connectedAny
            ? 'connectedAny'
            : 'disconnectedAll',
      }),
      onBluetoothFailClosedChanged: (v) => emit({'bluetoothFailClosed': v}),
      onAddBluetooth: meta.onPickBluetooth,
    );
  }

  Widget _buildLogic(BuildContext context) {
    final p = LockinPalette.of(context);
    final options = const [
      (
        FlowNodeKind.logicAll,
        'ALL (AND)',
        'Every connected upstream block must match before firing.',
      ),
      (
        FlowNodeKind.logicAny,
        'ANY (OR)',
        'Fires as soon as any single upstream block triggers.',
      ),
      (
        FlowNodeKind.logicNot,
        'NOT (Invert)',
        'Fires when the upstream condition is NOT satisfied.',
      ),
    ];
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        _FieldLabel('BOOLEAN GATE OPERATOR'),
        const SizedBox(height: 10),
        for (final opt in options) ...[
          Material(
            color: node.kind == opt.$1
                ? p.accent.withValues(alpha: 0.14)
                : p.surfaceHigh.withValues(alpha: 0.45),
            shape: RoundedRectangleBorder(
              borderRadius: BorderRadius.circular(14),
              side: BorderSide(
                color: node.kind == opt.$1
                    ? p.accent.withValues(alpha: 0.7)
                    : p.line,
              ),
            ),
            child: InkWell(
              borderRadius: BorderRadius.circular(14),
              onTap: () => widget.onChanged(
                node.copyWith(kind: opt.$1, title: opt.$2, summary: opt.$3),
              ),
              child: Padding(
                padding: const EdgeInsets.all(14),
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Text(
                      opt.$2,
                      style: LockinType.body(p).copyWith(
                        fontWeight: FontWeight.w700,
                        color: node.kind == opt.$1 ? p.accent : p.text,
                      ),
                    ),
                    const SizedBox(height: 3),
                    Text(opt.$3, style: LockinType.small(p)),
                  ],
                ),
              ),
            ),
          ),
          const SizedBox(height: 8),
        ],
      ],
    );
  }
}

class _FieldLabel extends StatelessWidget {
  const _FieldLabel(this.text);
  final String text;

  @override
  Widget build(BuildContext context) {
    final p = LockinPalette.of(context);
    return Text(
      text,
      style: LockinType.caption(p)
          .copyWith(fontSize: 11.5, letterSpacing: 1.0, color: p.muted),
    );
  }
}

class _TimePickTile extends StatelessWidget {
  const _TimePickTile({
    required this.label,
    required this.value,
    required this.onTap,
  });

  final String label;
  final String value;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final p = LockinPalette.of(context);
    return Material(
      color: p.surfaceHigh.withValues(alpha: 0.55),
      shape: RoundedRectangleBorder(
        borderRadius: BorderRadius.circular(14),
        side: BorderSide(color: p.line),
      ),
      child: InkWell(
        borderRadius: BorderRadius.circular(14),
        onTap: onTap,
        child: Padding(
          padding: const EdgeInsets.symmetric(horizontal: 14, vertical: 12),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Text(label, style: LockinType.small(p)),
              const SizedBox(height: 4),
              Row(
                children: [
                  Expanded(
                    child: Text(
                      value,
                      style: LockinType.body(p).copyWith(
                        fontSize: 16,
                        fontWeight: FontWeight.w700,
                        color: p.accent,
                      ),
                    ),
                  ),
                  Icon(Icons.schedule_rounded, size: 16, color: p.muted),
                ],
              ),
            ],
          ),
        ),
      ),
    );
  }
}

class _ToggleRow extends StatelessWidget {
  const _ToggleRow({
    required this.title,
    required this.subtitle,
    required this.value,
    required this.onChanged,
  });

  final String title;
  final String subtitle;
  final bool value;
  final ValueChanged<bool> onChanged;

  @override
  Widget build(BuildContext context) {
    final p = LockinPalette.of(context);
    return Container(
      padding: const EdgeInsets.symmetric(horizontal: 14, vertical: 10),
      decoration: BoxDecoration(
        color: p.surfaceHigh.withValues(alpha: 0.45),
        borderRadius: BorderRadius.circular(14),
        border: Border.all(color: p.line),
      ),
      child: Row(
        children: [
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(title, style: LockinType.body(p)),
                Text(subtitle, style: LockinType.small(p)),
              ],
            ),
          ),
          const SizedBox(width: 10),
          LockinSwitch(value: value, onChanged: onChanged),
        ],
      ),
    );
  }
}

class _RemovableTag extends StatelessWidget {
  const _RemovableTag({required this.label, required this.onRemove});

  final String label;
  final VoidCallback onRemove;

  @override
  Widget build(BuildContext context) {
    final p = LockinPalette.of(context);
    return Container(
      padding: const EdgeInsets.fromLTRB(12, 6, 6, 6),
      decoration: BoxDecoration(
        color: p.surfaceHigh.withValues(alpha: 0.7),
        borderRadius: BorderRadius.circular(LockinRadius.pill),
        border: Border.all(color: p.line),
      ),
      child: Row(
        mainAxisSize: MainAxisSize.min,
        children: [
          Text(
            label,
            style: LockinType.small(p)
                .copyWith(color: p.text, fontWeight: FontWeight.w600),
          ),
          const SizedBox(width: 4),
          InkWell(
            onTap: onRemove,
            borderRadius: BorderRadius.circular(12),
            child: Padding(
              padding: const EdgeInsets.all(2),
              child: Icon(Icons.close_rounded, size: 15, color: p.muted),
            ),
          ),
        ],
      ),
    );
  }
}
