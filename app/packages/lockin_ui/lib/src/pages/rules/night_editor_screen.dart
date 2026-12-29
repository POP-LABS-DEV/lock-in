import 'dart:async';

import 'package:flutter/material.dart';

import '../../colors.dart';
import '../../components/clock_picker.dart';
import '../../lockin_button.dart';
import '../../lockin_card.dart';
import '../../lockin_chip.dart';
import '../../lockin_group.dart';
import '../../lockin_list.dart';
import '../../lockin_pill.dart';
import '../../lockin_scaffold.dart';
import '../../lockin_switch.dart';
import '../../notice_banner.dart';
import '../../section_label.dart';
import '../../time_span.dart';
import '../../type.dart';
import '../../value_picker.dart';
import '../../weekday_strip.dart';
import 'allowed_app.dart';
import 'choice_row.dart';
import 'minute_label.dart';
import 'night_draft.dart';
import 'target_icon.dart';

part 'night_editor_widgets.dart';

class NightEditorScreen extends StatefulWidget {
  const NightEditorScreen({
    super.key,
    this.draft = const NightDraft(),
    this.onBack,
    this.onSave,
    this.onSaveAll,
    this.onToggleEnabled,
    this.onAllowed,
    this.rearmLabel,
    this.error,
    this.notice,
    this.onDismissNotice,
    this.statusBanner,
    this.thisDevice,
  });

  final NightDraft draft;
  final VoidCallback? onBack;
  final void Function(NightDraft draft)? onSave;
  final Future<void> Function(NightDraft draft)? onSaveAll;
  final Future<bool?> Function(bool nextEnabled)? onToggleEnabled;
  final Future<List<AllowedApp>?> Function(List<AllowedApp> current)? onAllowed;
  final String? rearmLabel;
  final String? error;
  final String? notice;
  final VoidCallback? onDismissNotice;
  final Widget? statusBanner;
  final Widget? thisDevice;

  @override
  State<NightEditorScreen> createState() => _NightEditorScreenState();
}

class _NightEditorScreenState extends State<NightEditorScreen> {
  static const _lights = <int>[20 * 60, 21 * 60, 22 * 60, 23 * 60];
  static const _wakes = <int>[5 * 60, 6 * 60, 7 * 60, 8 * 60];
  static const _windDowns = <int>[
    0,
    5,
    10,
    15,
    20,
    25,
    30,
    35,
    40,
    45,
    50,
    55,
    60,
  ];
  static const _everyNight = <int>{0, 1, 2, 3, 4, 5, 6};
  static const _schoolNights = <int>{0, 1, 2, 3, 6};
  static const _weekendNights = <int>{4, 5};

  late bool _enabled = widget.draft.enabled;
  late final Set<int> _days = {...widget.draft.days};
  late int _lightsOut = widget.draft.lightsOut;
  late int _wake = widget.draft.wake;
  late int _windDown = widget.draft.windDown;
  late int _passes = widget.draft.passes;
  late int _passMinutes = widget.draft.passMinutes;
  late int _budget = widget.draft.budgetMinutes;
  late int _dead = widget.draft.deadMinutes;
  late List<AllowedApp> _allowed = [...widget.draft.allowed];
  late final List<String> _rules = [...widget.draft.rules];

  NightDraft _current() => NightDraft(
    id: widget.draft.id,
    enabled: _enabled,
    days: {..._days},
    lightsOut: _lightsOut,
    wake: _wake,
    windDown: _windDown,
    allowed: [..._allowed],
    passes: _passes,
    passMinutes: _passMinutes,
    budgetMinutes: _budget,
    deadMinutes: _dead,
    rules: _rules,
    profileId: widget.draft.profileId,
  );

  String get _summary {
    final lights = minuteLabel(_lightsOut);
    final wake = minuteLabel(_wake);
    final block = widget.thisDevice != null
        ? 'Participating devices follow this schedule from $lights to $wake.'
        : 'Apps that are not allowed stay blocked from $lights to $wake.';
    return _windDown <= 0
        ? block
        : 'A lights-out warning $_windDown minutes before $lights. $block';
  }

  String get _spanLabel {
    final diff = (_wake - _lightsOut + 1440) % 1440;
    if (diff == 0) return '24h';
    final h = diff ~/ 60;
    final m = diff % 60;
    return m == 0 ? '${h}h night' : '${h}h ${m}m';
  }

  bool _sameDays(Set<int> target) =>
      _days.length == target.length && _days.containsAll(target);

  Future<void> _editAllowed() async {
    final next = await widget.onAllowed?.call(_allowed);
    if (!mounted || next == null) return;
    setState(() => _allowed = [...next]);
  }

  Future<void> _pickMinute({required bool lights}) async {
    final picked = await pickClock(context, lights ? _lightsOut : _wake);
    if (!mounted || picked == null) return;
    setState(() => lights ? _lightsOut = picked : _wake = picked);
  }

  Future<void> _toggleEnabled(bool value) async {
    final handler = widget.onToggleEnabled;
    if (handler != null) {
      final applied = await handler(value);
      if (!mounted || applied != true) return;
    }
    setState(() => _enabled = value);
  }

  String _minuteChip(int minutes) => minutes == 0 ? 'Off' : '$minutes min';

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final error = widget.error;
    final notice = widget.notice;
    final statusBanner = widget.statusBanner;
    final rearmText = widget.rearmLabel;
    final accentColor = _enabled ? palette.accent : palette.faint;

    return LockinScaffold(
      title: widget.thisDevice == null ? 'Night' : 'Night Contract',
      onBack: widget.onBack,
      footer: Center(
        heightFactor: 1,
        child: ConstrainedBox(
          constraints: const BoxConstraints(maxWidth: 640),
          child: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              if (notice != null && notice.isNotEmpty) ...[
                _SavedBanner(
                  message: notice,
                  onDismiss: widget.onDismissNotice,
                ),
                const SizedBox(height: 10),
              ],
              SizedBox(
                width: double.infinity,
                child: LockinButton(
                  label: widget.thisDevice == null
                      ? 'Save night'
                      : 'Save Night Contract',
                  onPressed: () {
                    final draft = _current();
                    if (widget.onSaveAll != null) {
                      unawaited(widget.onSaveAll!(draft));
                    } else {
                      widget.onSave?.call(draft);
                    }
                  },
                ),
              ),
            ],
          ),
        ),
      ),
      body: Align(
        alignment: Alignment.topCenter,
        child: ConstrainedBox(
          constraints: const BoxConstraints(maxWidth: 640),
          child: LockinList(
            children: [
              if (error != null && error.isNotEmpty)
                NoticeBanner(tone: NoticeTone.warning, message: error),
              ?statusBanner,
              LockinCard(
                sideBar: _enabled ? palette.accent : palette.line,
                glow: _enabled ? palette.accent : null,
                borderColor: _enabled
                    ? palette.accent.withValues(alpha: 0.35)
                    : null,
                padding: const EdgeInsets.all(16),
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Row(
                      children: [
                        LockinPill(
                          label: _enabled ? 'On' : 'Off',
                          tone: _enabled
                              ? LockinTone.accent
                              : LockinTone.neutral,
                          dot: _enabled,
                        ),
                        const SizedBox(width: 6),
                        LockinPill(label: _spanLabel, tone: LockinTone.neutral),
                        if (!_enabled && rearmText != null) ...[
                          const SizedBox(width: 6),
                          LockinPill(
                            label: rearmText,
                            tone: LockinTone.accent,
                            icon: Icons.timer_outlined,
                          ),
                        ],
                        const Spacer(),
                        LockinSwitch(
                          value: _enabled,
                          onChanged: (v) => unawaited(_toggleEnabled(v)),
                        ),
                      ],
                    ),
                    const SizedBox(height: 12),
                    Text(
                      _summary,
                      style: LockinType.title(palette).copyWith(fontSize: 16),
                    ),
                    const SizedBox(height: 14),
                    _NightWindowBar(
                      lightsOut: _lightsOut,
                      wake: _wake,
                      windDown: _windDown,
                      enabled: _enabled,
                    ),
                  ],
                ),
              ),
              const SectionLabel(text: 'Schedule'),
              LockinCard(
                padding: const EdgeInsets.all(16),
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Row(
                      children: [
                        Text('Which nights', style: LockinType.title(palette)),
                        const Spacer(),
                        Text(
                          '${_days.length} of 7',
                          style: LockinType.small(palette)
                              .copyWith(color: palette.faint),
                        ),
                      ],
                    ),
                    const SizedBox(height: 10),
                    WeekdayStrip(
                      selected: _days,
                      onToggle: (day) => setState(() {
                        if (!_days.remove(day)) _days.add(day);
                      }),
                    ),
                    const SizedBox(height: 10),
                    Wrap(
                      spacing: 8,
                      runSpacing: 8,
                      children: [
                        LockinChip(
                          label: 'Every night',
                          selected: _sameDays(_everyNight),
                          dense: true,
                          onTap: () => setState(() {
                            _days
                              ..clear()
                              ..addAll(_everyNight);
                          }),
                        ),
                        LockinChip(
                          label: 'Sun–Thu',
                          selected: _sameDays(_schoolNights),
                          dense: true,
                          onTap: () => setState(() {
                            _days
                              ..clear()
                              ..addAll(_schoolNights);
                          }),
                        ),
                        LockinChip(
                          label: 'Fri–Sat',
                          selected: _sameDays(_weekendNights),
                          dense: true,
                          onTap: () => setState(() {
                            _days
                              ..clear()
                              ..addAll(_weekendNights);
                          }),
                        ),
                      ],
                    ),
                    const SizedBox(height: 14),
                    Divider(color: palette.line, height: 1),
                    const SizedBox(height: 14),
                    Stack(
                      children: [
                        TimeSpan(
                          startLabel: 'Lights out',
                          start: minuteLabel(_lightsOut),
                          startHint: 'Blocks begin',
                          endLabel: 'Wake',
                          end: minuteLabel(_wake),
                          endHint: 'Night ends',
                        ),
                        Positioned.fill(
                          child: Row(
                            children: [
                              Expanded(
                                child: GestureDetector(
                                  key: const ValueKey('lights-out'),
                                  behavior: HitTestBehavior.opaque,
                                  onTap: () =>
                                      unawaited(_pickMinute(lights: true)),
                                ),
                              ),
                              const SizedBox(width: LockinSpace.sm),
                              Expanded(
                                child: GestureDetector(
                                  behavior: HitTestBehavior.opaque,
                                  onTap: () =>
                                      unawaited(_pickMinute(lights: false)),
                                ),
                              ),
                            ],
                          ),
                        ),
                      ],
                    ),
                    const SizedBox(height: 12),
                    Text(
                      'LIGHTS OUT PRESETS',
                      style: LockinType.caption(palette),
                    ),
                    const SizedBox(height: 6),
                    ChoiceRow<int>(
                      labels: [for (final m in _lights) shortMinute(m)],
                      values: _lights,
                      selected: _lightsOut,
                      onSelected: (v) => setState(() => _lightsOut = v),
                    ),
                    const SizedBox(height: 10),
                    Text('WAKE PRESETS', style: LockinType.caption(palette)),
                    const SizedBox(height: 6),
                    ChoiceRow<int>(
                      labels: [for (final m in _wakes) shortMinute(m)],
                      values: _wakes,
                      selected: _wake,
                      onSelected: (v) => setState(() => _wake = v),
                    ),
                  ],
                ),
              ),
              const SectionLabel(text: 'Wind down warning'),
              ValuePicker<int>(
                values: _windDowns,
                selected: _windDown,
                label: _minuteChip,
                onChanged: (v) => setState(() => _windDown = v),
              ),
              if (widget.thisDevice != null) ...[
                const SectionLabel(text: 'This device'),
                widget.thisDevice!,
              ],
              _NightPassesSection(
                supportsDisarm: widget.thisDevice != null,
                passes: _passes,
                passMinutes: _passMinutes,
                budget: _budget,
                dead: _dead,
                onPassesChanged: (v) => setState(() => _passes = v),
                onPassMinutesChanged: (v) => setState(() => _passMinutes = v),
                onBudgetChanged: (v) => setState(() => _budget = v),
                onDeadChanged: (v) => setState(() => _dead = v),
              ),
              if (widget.thisDevice == null) ...[
                SectionLabel(
                  text: 'Allowed',
                  trailing: _allowed.isEmpty ? 'None' : '${_allowed.length}',
                ),
                if (_allowed.isEmpty)
                  Text(
                    'Nothing is on the allowed list yet.',
                    style: LockinType.body(palette),
                  )
                else
                  Wrap(
                    spacing: 8,
                    runSpacing: 8,
                    children: [
                      for (final app in _allowed)
                        LockinChip(
                          label: app.name,
                          leading: TargetIcon(
                            name: app.name,
                            image: app.image,
                            icon: app.icon,
                            size: 14,
                          ),
                          dense: true,
                          onRemove: () => setState(() => _allowed.remove(app)),
                        ),
                    ],
                  ),
                const SizedBox(height: 8),
                LockinGroup(
                  children: [
                    GroupRow(
                      icon: Icons.verified_user_outlined,
                      title: 'Allowed at night',
                      subtitle: 'Apps that stay open after lights out',
                      chevron: true,
                      onTap: widget.onAllowed == null
                          ? null
                          : () => unawaited(_editAllowed()),
                    ),
                  ],
                ),
              ],
              if (_rules.isNotEmpty) ...[
                const SectionLabel(text: 'Rules on this night'),
                LockinGroup(
                  children: [
                    for (final rule in _rules)
                      GroupRow(
                        icon: Icons.layers_outlined,
                        tone: LockinTone.neutral,
                        title: rule,
                      ),
                  ],
                ),
              ],
              if (accentColor != palette.accent) const SizedBox.shrink(),
            ],
          ),
        ),
      ),
    );
  }
}

class _SavedBanner extends StatelessWidget {
  const _SavedBanner({required this.message, this.onDismiss});

  final String message;
  final VoidCallback? onDismiss;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final color = palette.ok;
    return LockinCard(
      key: const Key('night-saved-banner'),
      color: palette.tint(color, 0.10),
      borderColor: color.withValues(alpha: 0.34),
      padding: const EdgeInsets.fromLTRB(12, 10, 8, 10),
      child: Row(
        children: [
          Icon(Icons.check_circle_outline_rounded, size: 18, color: color),
          const SizedBox(width: 10),
          Expanded(
            child: Text(
              message,
              style: LockinType.small(palette).copyWith(
                color: palette.text,
                fontSize: 13,
                fontWeight: FontWeight.w600,
              ),
            ),
          ),
          if (onDismiss != null)
            IconButton(
              tooltip: 'Dismiss',
              onPressed: onDismiss,
              icon: Icon(Icons.close_rounded, size: 16, color: palette.muted),
              visualDensity: VisualDensity.compact,
              constraints: const BoxConstraints(minWidth: 28, minHeight: 28),
              padding: EdgeInsets.zero,
            ),
        ],
      ),
    );
  }
}
