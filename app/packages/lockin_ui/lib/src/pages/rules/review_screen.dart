import 'package:flutter/material.dart';
import 'package:flutter/services.dart' show Uint8List;

import '../../colors.dart';
import '../../components/charts/daily_bar_chart.dart';
import '../../components/charts/hourly_activity_chart.dart';
import '../../components/charts/segmented_proportion_bar.dart';
import '../../lockin_button.dart';
import '../../lockin_card.dart';
import '../../lockin_group.dart';
import '../../lockin_scaffold.dart';
import '../../lockin_switch.dart';
import '../../lockin_text_field.dart';
import '../../notice_banner.dart';
import '../../section_label.dart';
import '../../type.dart';
import 'minute_label.dart';
import 'review/app_usage_sheet.dart';
import 'review/review_apps_section.dart';
import 'review/review_enforcement_section.dart';
import 'review/review_hero_card.dart';
import 'review_week.dart';

/// Unified, data-dense Usage & Review dashboard with interactive Week / Day
/// switching, real launcher icons, and reusable Lock-In chart components.
class ReviewScreen extends StatefulWidget {
  const ReviewScreen({
    super.key,
    this.week = const ReviewWeek(),
    this.initialDayIndex,
    this.siteIcons = const {},
    this.nsfwHosts = const {},
    this.onBack,
    this.onWeeklyReview,
    this.onReflection,
    this.onSuggestion,
    this.onUsageAccess,
    this.onCreateRuleForApp,
    this.onCreateRuleForSite,
  });

  final ReviewWeek week;

  /// Optional 0..6 index to open focused on a specific day (Mon..Sun).
  final int? initialDayIndex;

  /// Safe resolved favicons keyed by host (or normalized host).
  final Map<String, Uint8List> siteIcons;

  /// Hosts flagged as adult/NSFW so they always fall back to the globe icon.
  final Set<String> nsfwHosts;
  final VoidCallback? onBack;
  final ValueChanged<bool>? onWeeklyReview;
  final ValueChanged<String>? onReflection;
  final ValueChanged<String>? onSuggestion;
  final VoidCallback? onUsageAccess;
  final ValueChanged<AppUsageEntry>? onCreateRuleForApp;
  final ValueChanged<SiteUsageEntry>? onCreateRuleForSite;

  @override
  State<ReviewScreen> createState() => _ReviewScreenState();
}

class _ReviewScreenState extends State<ReviewScreen> {
  late final TextEditingController _reflection;
  int? _selectedDayIndex;
  String? _inspectedAppId;

  @override
  void initState() {
    super.initState();
    _reflection = TextEditingController(text: widget.week.reflection);
    _selectedDayIndex = _validDayIndex(widget.initialDayIndex);
  }

  @override
  void didUpdateWidget(ReviewScreen oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (oldWidget.week.reflection != widget.week.reflection &&
        _reflection.text != widget.week.reflection) {
      _reflection.text = widget.week.reflection;
    }
    _selectedDayIndex = _validDayIndex(_selectedDayIndex);
    if (_inspectedAppId != null &&
        _resolveInspectedApp(_activeApps(_selectedDayIndex)) == null) {
      _inspectedAppId = null;
    }
  }

  @override
  void dispose() {
    _reflection.dispose();
    super.dispose();
  }

  int? _validDayIndex(int? index) {
    if (index == null) return null;
    if (index < 0 || index >= widget.week.daily.length) return null;
    return index;
  }

  List<AppUsageEntry> _activeApps(int? dayIdx) {
    if (dayIdx == null) return widget.week.apps;
    return widget.week.daily[dayIdx].apps;
  }

  AppUsageEntry? _resolveInspectedApp(List<AppUsageEntry> activeApps) {
    final id = _inspectedAppId;
    if (id == null) return null;
    for (final app in activeApps) {
      if (app.appId == id) return app;
    }
    return null;
  }

  void _selectDay(int? idx) {
    setState(() {
      _selectedDayIndex = idx;
      _inspectedAppId = null;
    });
  }

  void _dismissSheet() {
    if (_inspectedAppId == null) return;
    setState(() => _inspectedAppId = null);
  }

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final week = widget.week;
    final dayIdx = _validDayIndex(_selectedDayIndex);
    final selectedDay = dayIdx == null ? null : week.daily[dayIdx];

    final activeHours =
        selectedDay != null && selectedDay.hourlyMs.any((ms) => ms > 0)
        ? selectedDay.hourlyMs
        : week.hours;
    final activeBlockHours = selectedDay != null
        ? selectedDay.blockHours
        : week.blockHours;
    final activeApps = selectedDay != null ? selectedDay.apps : week.apps;
    final activeSites = selectedDay != null ? selectedDay.sites : week.sites;
    final activeTotalMs = selectedDay != null
        ? selectedDay.foregroundMs
        : week.totalForegroundMs;

    final visibleGrants = selectedDay == null
        ? week.grants
        : [
            for (final grant in week.grants)
              if (grant.dayIndex == null || grant.dayIndex == dayIdx) grant,
          ];

    final hasDailyChart = week.daily.any(
      (d) => d.foregroundMs > 0 || d.blocks > 0,
    );
    final hasHourlyChart = activeHours.any((ms) => ms > 0);
    final hasCategories = selectedDay == null && week.categories.isNotEmpty;

    final items = <Widget>[
      if (!week.usageAccess) ...[
        const NoticeBanner(
          message: 'Usage access is off, so app time is not counted.',
          tone: NoticeTone.warning,
        ),
        if (widget.onUsageAccess != null)
          LockinButton(
            label: 'Enable Usage Access',
            icon: Icons.bar_chart_rounded,
            onPressed: widget.onUsageAccess,
          ),
      ],
      if (week.usageAccess && !week.hasRows)
        const NoticeBanner(message: 'Nothing recorded in the last 7 days.'),
      if (week.usageAccess && week.hasRows) ...[
        if (week.daily.isNotEmpty)
          _ScopeBar(
            days: week.daily,
            selectedIndex: dayIdx,
            onSelect: _selectDay,
          ),
        ReviewHeroCard(week: week, selectedDay: selectedDay),
        if (hasDailyChart)
          LockinCard(
            padding: const EdgeInsets.fromLTRB(14, 14, 14, 12),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                Row(
                  children: [
                    Expanded(
                      child: Text(
                        'Daily Screen Time',
                        style: LockinType.title(palette).copyWith(fontSize: 15),
                      ),
                    ),
                    Text(
                      dayIdx == null ? 'Tap a day' : 'Tap again for week',
                      style: LockinType.small(palette)
                          .copyWith(fontSize: 11.5, color: palette.faint),
                    ),
                  ],
                ),
                const SizedBox(height: 10),
                DailyBarChart(
                  days: [
                    for (final d in week.daily)
                      DailyBarDatum(
                        label: d.shortLabel,
                        foregroundMs: d.foregroundMs,
                        lateNightMs: d.lateNightMs,
                        blocks: d.blocks,
                        isToday: d.isToday,
                      ),
                  ],
                  selectedIndex: dayIdx,
                  onSelectDay: _selectDay,
                ),
              ],
            ),
          ),
        if (hasHourlyChart)
          LockinCard(
            padding: const EdgeInsets.fromLTRB(14, 14, 14, 12),
            child: HourlyActivityChart(
              hoursMs: activeHours,
              blockHours: activeBlockHours,
              nightWindows: week.nightWindows,
              title: selectedDay == null
                  ? '24-Hour Rhythm'
                  : '${selectedDay.fullLabel} Rhythm',
              subtitle: selectedDay == null
                  ? 'Last 7 days · drag to inspect'
                  : 'Hourly breakdown · drag to inspect',
            ),
          ),
        if (hasCategories)
          LockinCard(
            padding: const EdgeInsets.fromLTRB(14, 14, 14, 14),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                Text(
                  'By Category',
                  style: LockinType.title(palette).copyWith(fontSize: 15),
                ),
                const SizedBox(height: 12),
                SegmentedProportionBar(
                  segments: [
                    for (final cat in week.categories)
                      ProportionSegment(
                        id: cat.id,
                        label: cat.label,
                        valueMs: cat.foregroundMs,
                      ),
                  ],
                ),
              ],
            ),
          ),
        if (activeApps.isNotEmpty)
          ReviewAppsCard(
            apps: activeApps,
            totalMs: activeTotalMs,
            title: selectedDay == null
                ? 'Top Apps'
                : '${selectedDay.fullLabel} Apps',
            onSelectApp: (app) => setState(() => _inspectedAppId = app.appId),
          ),
        if (activeSites.isNotEmpty)
          ReviewSitesCard(
            sites: activeSites,
            siteIcons: widget.siteIcons,
            nsfwHosts: widget.nsfwHosts,
            onSelectSite: widget.onCreateRuleForSite,
          ),
      ],
      if (week.fires.isNotEmpty ||
          visibleGrants.isNotEmpty ||
          week.why.isNotEmpty) ...[
        const SectionLabel(text: 'Enforcement'),
        ReviewEnforcementSection(
          fires: week.fires,
          grants: visibleGrants,
          why: week.why,
        ),
      ],
      if (week.suggestions.isNotEmpty) ...[
        const SectionLabel(text: 'Suggestions'),
        ReviewSuggestionsCard(
          suggestions: week.suggestions,
          onSuggestion: widget.onSuggestion,
        ),
      ],
      const SectionLabel(text: 'Weekly Check-In'),
      LockinGroup(
        children: [
          GroupRow(
            icon: Icons.notifications_none_rounded,
            tone: week.weeklyReview ? LockinTone.accent : LockinTone.neutral,
            title: 'Weekly review',
            subtitle: _schedule(week),
            trailing: LockinSwitch(
              value: week.weeklyReview,
              onChanged: widget.onWeeklyReview,
            ),
          ),
        ],
      ),
      const SectionLabel(text: 'Reflection'),
      LockinTextField(
        hint: 'What do you want to change next week?',
        controller: _reflection,
        onChanged: widget.onReflection,
      ),
    ];

    final inspected = _resolveInspectedApp(activeApps);

    return PopScope(
      canPop: inspected == null,
      onPopInvokedWithResult: (didPop, _) {
        if (!didPop && inspected != null) _dismissSheet();
      },
      child: Stack(
        children: [
          LockinScaffold(
            title: 'Review',
            onBack: widget.onBack,
            body: SingleChildScrollView(
              padding: const EdgeInsets.fromLTRB(20, 8, 20, 32),
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  for (var i = 0; i < items.length; i++) ...[
                    if (i > 0)
                      SizedBox(
                        height: items[i] is SectionLabel
                            ? 22
                            : (items[i - 1] is SectionLabel ? 10 : 12),
                      ),
                    items[i],
                  ],
                ],
              ),
            ),
          ),
          if (inspected != null)
            AppUsageSheet(
              key: ValueKey('app-usage-sheet-${inspected.appId}'),
              app: inspected,
              nightWindows: week.nightWindows,
              onDismiss: _dismissSheet,
              onCreateRule: widget.onCreateRuleForApp == null
                  ? null
                  : () {
                      final target = inspected;
                      _dismissSheet();
                      widget.onCreateRuleForApp!(target);
                    },
            ),
        ],
      ),
    );
  }
}

class _ScopeBar extends StatelessWidget {
  const _ScopeBar({
    required this.days,
    required this.selectedIndex,
    required this.onSelect,
  });

  final List<ReviewDay> days;
  final int? selectedIndex;
  final ValueChanged<int?> onSelect;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    Widget pill({
      required String label,
      required bool selected,
      required bool highlight,
      required VoidCallback onTap,
      int flex = 1,
    }) {
      return Expanded(
        flex: flex,
        child: Material(
          color: selected ? palette.accent : Colors.transparent,
          borderRadius: BorderRadius.circular(LockinRadius.pill),
          clipBehavior: Clip.antiAlias,
          child: InkWell(
            onTap: onTap,
            child: Padding(
              padding: const EdgeInsets.symmetric(vertical: 8),
              child: Text(
                label,
                textAlign: TextAlign.center,
                maxLines: 1,
                style: LockinType.small(palette).copyWith(
                  fontSize: 11.5,
                  fontWeight: selected || highlight
                      ? FontWeight.w700
                      : FontWeight.w500,
                  color: selected
                      ? palette.onAccent
                      : (highlight ? palette.accent : palette.muted),
                ),
              ),
            ),
          ),
        ),
      );
    }

    return Container(
      padding: const EdgeInsets.all(3),
      decoration: BoxDecoration(
        color: palette.surface,
        borderRadius: BorderRadius.circular(LockinRadius.pill),
        border: Border.all(color: palette.line),
      ),
      child: Row(
        children: [
          pill(
            label: 'Week',
            selected: selectedIndex == null,
            highlight: false,
            flex: 12,
            onTap: () => onSelect(null),
          ),
          for (var i = 0; i < days.length; i++)
            pill(
              label: days[i].shortLabel,
              selected: selectedIndex == i,
              highlight: days[i].isToday,
              flex: 10,
              onTap: () => onSelect(selectedIndex == i ? null : i),
            ),
        ],
      ),
    );
  }
}

String _schedule(ReviewWeek week) {
  if (!week.weeklyReview || week.reviewDay <= 0 || week.reviewDay > 7) {
    return 'No reminder';
  }
  const names = [
    '',
    'Monday',
    'Tuesday',
    'Wednesday',
    'Thursday',
    'Friday',
    'Saturday',
    'Sunday',
  ];
  return '${names[week.reviewDay]} at ${minuteLabel(week.reviewMinute)}';
}
