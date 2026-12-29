import 'package:flutter/material.dart';

import '../../../colors.dart';
import '../../../lockin_button.dart';
import '../../../lockin_card.dart';
import '../../../notice_banner.dart';
import '../../../section_label.dart';
import '../../../type.dart';
import '../rule_target.dart';
import 'preview_timeline.dart';
import 'replay_tab.dart';
import 'rule_preview_view.dart';
import 'what_if_tab.dart';

/// Interactive modal bottom sheet with Now, Use for min, and Replay tabs.
class PreviewSheet extends StatefulWidget {
  const PreviewSheet({
    super.key,
    required this.view,
    this.tab = PreviewTab.now,
    required this.onRequest,
    this.replayDays = const [],
    this.targets = const [],
  });

  final RulePreviewView? view;
  final PreviewTab tab;
  final void Function(PreviewRequest request) onRequest;
  final List<DateTime> replayDays;
  final List<RuleTarget> targets;

  @override
  State<PreviewSheet> createState() => _PreviewSheetState();
}

class _PreviewSheetState extends State<PreviewSheet> {
  late PreviewTab _tab;
  late String _selectedAppId;
  late bool _useCustomApp;
  String _customAppId = '';
  int _whatIfMinutes = 15;
  bool _assumedUsed = false;
  int _alreadyUsedMinutes = 30;
  DateTime? _selectedDay;

  @override
  void initState() {
    super.initState();
    _tab = widget.tab;
    _useCustomApp = widget.targets.isEmpty;
    _selectedAppId = widget.targets.isEmpty ? '' : widget.targets.first.id;
    _selectedDay = widget.replayDays.isEmpty ? null : widget.replayDays.first;
  }

  @override
  void didUpdateWidget(PreviewSheet oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (widget.targets.isEmpty) {
      _selectedAppId = '';
      _useCustomApp = true;
    } else if (!_useCustomApp &&
        !widget.targets.any((t) => t.id == _selectedAppId)) {
      _selectedAppId = widget.targets.first.id;
    }
    if (_selectedDay == null && widget.replayDays.isNotEmpty) {
      _selectedDay = widget.replayDays.first;
    }
  }

  String get _activeWhatIfAppId =>
      _useCustomApp ? _customAppId.trim() : _selectedAppId;

  void _selectTab(PreviewTab next) {
    setState(() => _tab = next);
    switch (next) {
      case PreviewTab.now:
        widget.onRequest(PreviewNowRequest(_selectedAppId));
      case PreviewTab.whatIf:
        _requestWhatIf();
      case PreviewTab.replay:
        final day = _selectedDay;
        if (day != null) widget.onRequest(PreviewReplayRequest(day));
    }
  }

  void _updateWhatIf({
    String? appId,
    bool? useCustomApp,
    String? customAppId,
    int? minutes,
    bool? assumedUsed,
    int? alreadyUsedMinutes,
    bool? run,
  }) {
    setState(() {
      if (useCustomApp != null) _useCustomApp = useCustomApp;
      if (appId != null) {
        _selectedAppId = appId;
        if (useCustomApp == null) _useCustomApp = false;
      }
      if (customAppId != null) {
        _customAppId = customAppId;
        if (useCustomApp == null) _useCustomApp = true;
      }
      if (minutes != null) _whatIfMinutes = minutes;
      if (assumedUsed != null) _assumedUsed = assumedUsed;
      if (alreadyUsedMinutes != null) _alreadyUsedMinutes = alreadyUsedMinutes;
    });
    if (run ?? true) _requestWhatIf();
  }

  void _requestWhatIf() {
    widget.onRequest(
      PreviewWhatIfRequest(
        appId: _activeWhatIfAppId,
        minutes: _whatIfMinutes,
        alreadyUsedMinutes: _assumedUsed ? _alreadyUsedMinutes : null,
      ),
    );
  }

  Widget _buildHandle(LockinPalette palette) => Center(
    child: Container(
      width: 36,
      height: 4,
      margin: const EdgeInsets.only(bottom: LockinSpace.md),
      decoration: BoxDecoration(
        color: palette.line,
        borderRadius: BorderRadius.circular(LockinRadius.pill),
      ),
    ),
  );

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final maxH = MediaQuery.sizeOf(context).height * 0.90;
    final bottomInset = MediaQuery.viewInsetsOf(context).bottom;
    return Material(
      color: palette.background,
      borderRadius: const BorderRadius.vertical(top: Radius.circular(24)),
      clipBehavior: Clip.antiAlias,
      child: ConstrainedBox(
        constraints: BoxConstraints(maxHeight: maxH),
        child: SafeArea(
          top: false,
          child: Padding(
            padding: EdgeInsets.fromLTRB(16, 8, 16, 16 + bottomInset),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                _buildHandle(palette),
                Row(
                  children: [
                    Expanded(
                      child: Text(
                        'Rule Simulator',
                        style: LockinType.hero(palette).copyWith(fontSize: 21),
                      ),
                    ),
                    IconButton(
                      onPressed: () => Navigator.of(context).maybePop(),
                      icon: Icon(Icons.close_rounded, color: palette.muted),
                      tooltip: 'Close',
                    ),
                  ],
                ),
                const SizedBox(height: LockinSpace.sm),
                _buildTabBar(palette),
                const SizedBox(height: LockinSpace.md),
                Expanded(
                  child: SingleChildScrollView(child: _buildTabBody(palette)),
                ),
              ],
            ),
          ),
        ),
      ),
    );
  }

  Widget _buildTabBody(LockinPalette palette) => switch (_tab) {
    PreviewTab.now => _buildNowTab(palette),
    PreviewTab.whatIf => WhatIfTab(
      view: widget.view,
      targets: widget.targets,
      selectedAppId: _selectedAppId,
      useCustomApp: _useCustomApp,
      customAppId: _customAppId,
      minutes: _whatIfMinutes,
      assumedUsed: _assumedUsed,
      alreadyUsedMinutes: _alreadyUsedMinutes,
      onChanged: _updateWhatIf,
      onRun: _requestWhatIf,
    ),
    PreviewTab.replay => ReplayTab(
      view: widget.view,
      replayDays: widget.replayDays,
      selectedDay: _selectedDay,
      onSelectDay: (day) {
        setState(() => _selectedDay = day);
        widget.onRequest(PreviewReplayRequest(day));
      },
    ),
  };

  Widget _buildNowTab(LockinPalette palette) {
    final current = widget.view;
    final boundary = current?.nextBoundary;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        LockinButton(
          key: const Key('test-now'),
          label: 'Test now',
          icon: Icons.refresh_rounded,
          kind: LockinButtonKind.secondary,
          onPressed: () => widget.onRequest(PreviewNowRequest(_selectedAppId)),
        ),
        const SizedBox(height: LockinSpace.md),
        if (current == null)
          const NoticeBanner(
            message: 'Tap Test now to evaluate this rule right now.',
          )
        else ...[
          PreviewVerdictCard(view: current, showBoundary: false),
          const SizedBox(height: LockinSpace.md),
          PreviewTimeline(
            spans: current.spans,
            events: current.events,
            quotaLimitMinutes: current.quotaLimitMinutes,
            scheduleWindows: current.scheduleWindows,
          ),
          if (boundary != null && boundary.isNotEmpty) ...[
            const SizedBox(height: LockinSpace.md),
            LockinCard(
              padding: const EdgeInsets.all(LockinSpace.md),
              child: Row(
                children: [
                  Icon(Icons.schedule_rounded, size: 18, color: palette.accent),
                  const SizedBox(width: LockinSpace.sm),
                  Expanded(
                    child: Text(
                      boundary,
                      style: LockinType.body(palette)
                          .copyWith(color: palette.text),
                    ),
                  ),
                ],
              ),
            ),
          ],
          if (current.diagnostics.isNotEmpty) ...[
            const SizedBox(height: LockinSpace.md),
            NoticeBanner(message: current.diagnostics.join(' • ')),
          ],
        ],
        if (widget.targets.length > 1) ...[
          const SizedBox(height: LockinSpace.md),
          const SectionLabel(text: 'Target app'),
          const SizedBox(height: LockinSpace.xs),
          PreviewTargetChips(
            targets: widget.targets,
            selectedId: _selectedAppId,
            onSelect: (id) {
              setState(() => _selectedAppId = id);
              widget.onRequest(PreviewNowRequest(id));
            },
          ),
        ],
      ],
    );
  }

  Widget _buildTabBar(LockinPalette palette) {
    const items = [
      (PreviewTab.now, 'Now', Key('preview-tab-now')),
      (PreviewTab.whatIf, 'Use for min', Key('preview-tab-what-if')),
      (PreviewTab.replay, 'Replay', Key('preview-tab-replay')),
    ];
    return Container(
      padding: const EdgeInsets.all(4),
      decoration: BoxDecoration(
        color: palette.surface,
        borderRadius: BorderRadius.circular(LockinRadius.control),
        border: Border.all(color: palette.line),
      ),
      child: Row(
        children: [
          for (final (tab, label, key) in items)
            Expanded(
              child: GestureDetector(
                key: key,
                behavior: HitTestBehavior.opaque,
                onTap: () => _selectTab(tab),
                child: Container(
                  height: 36,
                  alignment: Alignment.center,
                  decoration: BoxDecoration(
                    color: tab == _tab ? palette.surfaceHigh : null,
                    borderRadius: BorderRadius.circular(8),
                  ),
                  child: Text(
                    label,
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: LockinType.small(palette).copyWith(
                      fontSize: 13,
                      fontWeight: FontWeight.w600,
                      color: tab == _tab ? palette.text : palette.faint,
                    ),
                  ),
                ),
              ),
            ),
        ],
      ),
    );
  }
}
