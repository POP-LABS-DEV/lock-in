import 'package:flutter/material.dart';

import '../../../colors.dart';
import '../../../lockin_button.dart';
import '../../../lockin_card.dart';
import '../../../lockin_chip.dart';
import '../../../lockin_tabs.dart';
import '../../../lockin_text_field.dart';
import '../../../notice_banner.dart';
import '../../../type.dart';
import '../rule_target.dart';
import 'preview_timeline.dart';
import 'rule_preview_view.dart';

/// Interactive "Use for min" hypothetical usage tab inside the simulator sheet.
class WhatIfTab extends StatefulWidget {
  const WhatIfTab({
    super.key,
    required this.view,
    required this.targets,
    required this.selectedAppId,
    this.useCustomApp = false,
    this.customAppId = '',
    required this.minutes,
    required this.assumedUsed,
    required this.alreadyUsedMinutes,
    required this.onChanged,
    required this.onRun,
  });

  static const sessionMinuteChoices = [5, 10, 15, 30, 60];
  static const alreadyUsedChoices = [0, 15, 30, 60, 120];

  final RulePreviewView? view;
  final List<RuleTarget> targets;
  final String selectedAppId;
  final bool useCustomApp;
  final String customAppId;
  final int minutes;
  final bool assumedUsed;
  final int alreadyUsedMinutes;
  final void Function({
    String? appId,
    bool? useCustomApp,
    String? customAppId,
    int? minutes,
    bool? assumedUsed,
    int? alreadyUsedMinutes,
    bool? run,
  })
  onChanged;
  final VoidCallback onRun;

  @override
  State<WhatIfTab> createState() => _WhatIfTabState();
}

class _WhatIfTabState extends State<WhatIfTab> {
  late final TextEditingController _appController;
  late final TextEditingController _minutesController;
  late final TextEditingController _usedController;

  @override
  void initState() {
    super.initState();
    _appController = TextEditingController(text: widget.customAppId);
    _minutesController = TextEditingController(text: '${widget.minutes}');
    _usedController = TextEditingController(
      text: '${widget.alreadyUsedMinutes}',
    );
  }

  @override
  void didUpdateWidget(WhatIfTab oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (_appController.text != widget.customAppId) {
      _appController.text = widget.customAppId;
    }
    if (int.tryParse(_minutesController.text.trim()) != widget.minutes) {
      _minutesController.text = '${widget.minutes}';
    }
    if (int.tryParse(_usedController.text.trim()) !=
        widget.alreadyUsedMinutes) {
      _usedController.text = '${widget.alreadyUsedMinutes}';
    }
  }

  @override
  void dispose() {
    _appController.dispose();
    _minutesController.dispose();
    _usedController.dispose();
    super.dispose();
  }

  void _setMinutes(int value, {bool run = true}) {
    final clamped = value < 1 ? 1 : value;
    _minutesController.text = '$clamped';
    widget.onChanged(minutes: clamped, run: run);
  }

  void _setUsed(int value, {bool run = true}) {
    final clamped = value < 0 ? 0 : value;
    _usedController.text = '$clamped';
    widget.onChanged(alreadyUsedMinutes: clamped, run: run);
  }

  Widget _compactField(LockinPalette palette, Widget child) {
    final base = Theme.of(context);
    return Theme(
      data: base.copyWith(
        inputDecorationTheme: base.inputDecorationTheme.copyWith(
          isDense: true,
          fillColor: palette.surfaceHigh,
          contentPadding: const EdgeInsets.symmetric(
            horizontal: 12,
            vertical: 10,
          ),
        ),
      ),
      child: child,
    );
  }

  Widget _presetRow(List<int> choices, int selected, ValueChanged<int> onPick) {
    return Wrap(
      spacing: 6,
      runSpacing: 6,
      children: [
        for (final choice in choices)
          LockinChip(
            label: '$choice min',
            dense: true,
            selected: selected == choice,
            onTap: () => onPick(choice),
          ),
      ],
    );
  }

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final current = widget.view;
    final showCustomInput = widget.targets.isEmpty || widget.useCustomApp;

    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        LockinCard(
          padding: const EdgeInsets.all(14),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              Text('TARGET', style: LockinType.caption(palette)),
              const SizedBox(height: 8),
              if (widget.targets.isNotEmpty)
                Wrap(
                  spacing: 6,
                  runSpacing: 6,
                  children: [
                    for (final target in widget.targets)
                      LockinChip(
                        label: target.name,
                        dense: true,
                        selected:
                            !widget.useCustomApp &&
                            target.id == widget.selectedAppId,
                        onTap: () => widget.onChanged(
                          appId: target.id,
                          useCustomApp: false,
                          run: true,
                        ),
                      ),
                    LockinChip(
                      key: const Key('scenario-custom-app-chip'),
                      label: 'Custom app',
                      icon: Icons.edit_outlined,
                      dense: true,
                      selected: widget.useCustomApp,
                      onTap: () => widget.onChanged(
                        useCustomApp: !widget.useCustomApp,
                        run: false,
                      ),
                    ),
                  ],
                ),
              if (showCustomInput) ...[
                if (widget.targets.isNotEmpty) const SizedBox(height: 8),
                _compactField(
                  palette,
                  LockinTextField(
                    key: const Key('scenario-app'),
                    hint: 'Package ID (e.g. com.reddit.frontpage)',
                    controller: _appController,
                    minLines: 1,
                    maxLines: 1,
                    autocorrect: false,
                    enableSuggestions: false,
                    onChanged: (value) => widget.onChanged(
                      customAppId: value,
                      useCustomApp: true,
                      run: false,
                    ),
                  ),
                ),
                if (widget.targets.isEmpty) ...[
                  const SizedBox(height: 6),
                  Text(
                    'Leave blank to simulate rule-level target.',
                    style: LockinType.small(palette).copyWith(fontSize: 11.5),
                  ),
                ],
              ],
              Divider(height: 22, color: palette.line),
              Text('USE FOR', style: LockinType.caption(palette)),
              const SizedBox(height: 8),
              _presetRow(
                WhatIfTab.sessionMinuteChoices,
                widget.minutes,
                _setMinutes,
              ),
              const SizedBox(height: 8),
              _MinuteStepperRow(
                palette: palette,
                field: _compactField(
                  palette,
                  LockinTextField(
                    key: const Key('scenario-minutes'),
                    hint: 'Minutes',
                    controller: _minutesController,
                    minLines: 1,
                    maxLines: 1,
                    keyboardType: TextInputType.number,
                    onChanged: (text) {
                      final parsed = int.tryParse(text.trim());
                      if (parsed != null && parsed > 0) {
                        widget.onChanged(minutes: parsed, run: false);
                      }
                    },
                  ),
                ),
                onDecrement: () => _setMinutes(widget.minutes - 5, run: false),
                onIncrement: () => _setMinutes(widget.minutes + 5, run: false),
              ),
              Divider(height: 22, color: palette.line),
              Text('ALREADY USED TODAY', style: LockinType.caption(palette)),
              const SizedBox(height: 8),
              LockinTabs(
                labels: const ['Observed', 'Assumed'],
                selected: widget.assumedUsed ? 1 : 0,
                onSelected: (index) =>
                    widget.onChanged(assumedUsed: index == 1, run: true),
              ),
              if (!widget.assumedUsed) ...[
                const SizedBox(height: 8),
                Text(
                  "Uses today's observed device usage when available.",
                  style: LockinType.small(palette).copyWith(fontSize: 12),
                ),
              ] else ...[
                const SizedBox(height: 10),
                _presetRow(
                  WhatIfTab.alreadyUsedChoices,
                  widget.alreadyUsedMinutes,
                  _setUsed,
                ),
                const SizedBox(height: 8),
                _MinuteStepperRow(
                  palette: palette,
                  field: _compactField(
                    palette,
                    LockinTextField(
                      key: const Key('scenario-used'),
                      hint: 'Prior minutes',
                      controller: _usedController,
                      minLines: 1,
                      maxLines: 1,
                      keyboardType: TextInputType.number,
                      onChanged: (text) {
                        final parsed = int.tryParse(text.trim());
                        if (parsed != null && parsed >= 0) {
                          widget.onChanged(
                            alreadyUsedMinutes: parsed,
                            run: false,
                          );
                        }
                      },
                    ),
                  ),
                  onDecrement: () =>
                      _setUsed(widget.alreadyUsedMinutes - 5, run: false),
                  onIncrement: () =>
                      _setUsed(widget.alreadyUsedMinutes + 5, run: false),
                ),
              ],
            ],
          ),
        ),
        const SizedBox(height: LockinSpace.sm),
        Text(
          'App opens, fact changes, passes, and disconnected providers are excluded.',
          style: LockinType.small(palette)
              .copyWith(fontSize: 11.5, color: palette.faint),
        ),
        const SizedBox(height: LockinSpace.md),
        LockinButton(
          key: const Key('run-what-if'),
          label: 'Run simulation',
          icon: Icons.play_arrow_rounded,
          onPressed: widget.onRun,
        ),
        if (current != null) ...[
          const SizedBox(height: LockinSpace.lg),
          PreviewVerdictCard(view: current),
          const SizedBox(height: LockinSpace.md),
          PreviewTimeline(
            spans: current.spans,
            events: current.events,
            quotaLimitMinutes: current.quotaLimitMinutes,
            scheduleWindows: current.scheduleWindows,
          ),
          if (current.events.isNotEmpty) ...[
            const SizedBox(height: LockinSpace.md),
            PreviewEventList(events: current.events),
          ],
          if (current.diagnostics.isNotEmpty) ...[
            const SizedBox(height: LockinSpace.md),
            NoticeBanner(message: current.diagnostics.join(' • ')),
          ],
        ],
      ],
    );
  }
}

class _MinuteStepperRow extends StatelessWidget {
  const _MinuteStepperRow({
    required this.palette,
    required this.field,
    required this.onDecrement,
    required this.onIncrement,
  });

  final LockinPalette palette;
  final Widget field;
  final VoidCallback onDecrement;
  final VoidCallback onIncrement;

  Widget _stepButton(IconData icon, VoidCallback onTap) => Material(
    color: palette.surfaceHigh,
    shape: RoundedRectangleBorder(
      borderRadius: BorderRadius.circular(10),
      side: BorderSide(color: palette.line),
    ),
    clipBehavior: Clip.antiAlias,
    child: InkWell(
      onTap: onTap,
      child: SizedBox(
        width: 36,
        height: 38,
        child: Icon(icon, size: 18, color: palette.text),
      ),
    ),
  );

  @override
  Widget build(BuildContext context) {
    return Row(
      children: [
        Expanded(child: field),
        const SizedBox(width: 8),
        Text('min', style: LockinType.small(palette)),
        const SizedBox(width: 8),
        _stepButton(Icons.remove_rounded, onDecrement),
        const SizedBox(width: 6),
        _stepButton(Icons.add_rounded, onIncrement),
      ],
    );
  }
}
