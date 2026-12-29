import 'dart:async';

import 'package:flutter/material.dart';
import 'package:lockin_proto/lockin_proto.dart';

import '../../colors.dart';
import '../../lockin_group.dart';
import '../../lockin_list.dart';
import '../../lockin_pill.dart';
import '../../lockin_scaffold.dart';
import '../../lockin_switch.dart';
import '../../meta_line.dart';
import '../../notice_banner.dart';
import '../../section_label.dart';
import '../../type.dart';
import 'blocking_view.dart';
import 'rule_action.dart';

part 'blocking_strike_section.dart';

class BlockingDefaultsScreen extends StatefulWidget {
  const BlockingDefaultsScreen({
    super.key,
    this.view = const BlockingView(),
    this.onBack,
    this.onChanged,
    this.onStrikePolicyChanged,
    this.onReset,
    this.onWarn,
    this.error,
  });

  final BlockingView view;
  final VoidCallback? onBack;
  final Future<String?> Function({
    required bool pause,
    required bool buddy,
    required bool holdInstalls,
    required bool stopMedia,
    required String action,
    required int pauseSeconds,
  })?
  onChanged;
  final Future<String?> Function(PackageStrikePolicy policy)?
  onStrikePolicyChanged;
  final VoidCallback? onReset;
  final VoidCallback? onWarn;
  final String? error;

  @override
  State<BlockingDefaultsScreen> createState() => _BlockingDefaultsScreenState();
}

class _BlockingDefaultsScreenState extends State<BlockingDefaultsScreen> {
  static const _windowOptions = <({int m, String l})>[
    (m: 15, l: '15 minutes'),
    (m: 30, l: '30 minutes'),
    (m: 60, l: '1 hour'),
    (m: 120, l: '2 hours'),
    (m: 1440, l: '24 hours'),
    (m: 0, l: 'Usage day'),
  ];
  static const _suspendOptions = <({int m, String l})>[
    (m: 15, l: '15 minutes'),
    (m: 30, l: '30 minutes'),
    (m: 60, l: '1 hour'),
    (m: 120, l: '2 hours'),
    (m: 0, l: 'Rest of day'),
  ];

  late bool _pause;
  late bool _buddy;
  late bool _holdInstalls;
  late bool _stopMedia;
  late String _action;
  late int _pauseSeconds;
  late PackageStrikePolicy _strike;
  String? _error;

  @override
  void initState() {
    super.initState();
    _read(widget.view);
  }

  @override
  void didUpdateWidget(BlockingDefaultsScreen oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (oldWidget.view != widget.view) _read(widget.view);
  }

  void _read(BlockingView v) {
    _pause = v.pause;
    _buddy = v.buddy;
    _holdInstalls = v.holdInstalls;
    _stopMedia = v.stopMedia;
    _action = ruleActions.any((a) => a.available && a.id == v.actionId)
        ? v.actionId
        : 'launch';
    _pauseSeconds = v.pauseSeconds;
    _strike =
        v.strikePolicy?.deepCopy() ??
        PackageStrikePolicy(
          enabled: false,
          maxStrikes: 3,
          windowMinutes: 60,
          suspendMinutes: 30,
          countScreenBlocks: true,
          countKeywordBlocks: true,
          countRuleBlocks: true,
          osSuspend: true,
        );
    if (_strike.maxStrikes < 1) _strike.maxStrikes = 3;
  }

  Future<void> _updateStrike(
    void Function(PackageStrikePolicy p) mutate,
  ) async {
    final next = _strike.deepCopy();
    mutate(next);
    setState(() {
      _strike = next;
      _error = null;
    });
    final refusal = await widget.onStrikePolicyChanged?.call(next.deepCopy());
    if (!mounted || refusal == null) return;
    setState(() {
      _read(widget.view);
      _error = refusal;
    });
  }

  Future<void> _pickMinutes(
    String title,
    List<({int m, String l})> options,
    void Function(PackageStrikePolicy p, int m) apply,
  ) async {
    final picked = await showDialog<int>(
      context: context,
      builder: (ctx) => SimpleDialog(
        title: Text(title),
        children: [
          for (final o in options)
            SimpleDialogOption(
              onPressed: () => Navigator.pop(ctx, o.m),
              child: Text(o.l),
            ),
        ],
      ),
    );
    if (mounted && picked != null) await _updateStrike((p) => apply(p, picked));
  }

  Future<void> _change({
    bool? pause,
    bool? buddy,
    bool? holdInstalls,
    bool? stopMedia,
    String? action,
    int? pauseSeconds,
  }) async {
    setState(() {
      _pause = pause ?? _pause;
      _buddy = buddy ?? _buddy;
      _holdInstalls = holdInstalls ?? _holdInstalls;
      _stopMedia = stopMedia ?? _stopMedia;
      _action = action ?? _action;
      _pauseSeconds = pauseSeconds ?? _pauseSeconds;
      _error = null;
    });
    final refusal = await widget.onChanged?.call(
      pause: _pause,
      buddy: _buddy,
      holdInstalls: _holdInstalls,
      stopMedia: _stopMedia,
      action: _action,
      pauseSeconds: _pauseSeconds,
    );
    if (!mounted || refusal == null) return;
    setState(() {
      _read(widget.view);
      _error = refusal;
    });
  }

  Future<void> _pickAction() async {
    final picked = await showDialog<String>(
      context: context,
      builder: (ctx) => AlertDialog(
        title: const Text('What happens'),
        content: Column(
          mainAxisSize: MainAxisSize.min,
          children: [
            for (final a in ruleActions)
              if (a.available)
                ListTile(
                  title: Text(a.title),
                  subtitle: Text(a.subtitle),
                  onTap: () => Navigator.pop(ctx, a.id),
                ),
          ],
        ),
      ),
    );
    if (mounted && picked != null) await _change(action: picked);
  }

  Future<void> _pickPause() async {
    final c = TextEditingController(text: '$_pauseSeconds');
    final picked = await showDialog<int>(
      context: context,
      builder: (ctx) => AlertDialog(
        title: const Text('Pause length'),
        content: TextField(
          controller: c,
          keyboardType: TextInputType.number,
          decoration: const InputDecoration(hintText: 'Seconds'),
        ),
        actions: [
          TextButton(
            onPressed: () => Navigator.pop(ctx),
            child: const Text('Cancel'),
          ),
          TextButton(
            onPressed: () => Navigator.pop(ctx, int.tryParse(c.text.trim())),
            child: const Text('Save'),
          ),
        ],
      ),
    );
    c.dispose();
    if (mounted && picked != null && picked > 0) {
      await _change(pauseSeconds: picked);
    }
  }

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final v = widget.view;
    final fault = _error ?? widget.error;
    final strikes = _strike.maxStrikes.clamp(1, 20);
    return LockinScaffold(
      title: 'Blocking',
      onBack: widget.onBack,
      body: LockinList(
        children: [
          Text(
            'New rules start with these settings.',
            style: LockinType.body(palette),
          ),
          if (fault != null && fault.isNotEmpty)
            NoticeBanner(tone: NoticeTone.warning, message: fault),
          const SectionLabel(text: 'When a rule blocks'),
          LockinGroup(
            children: [
              GroupRow(
                icon: Icons.block,
                title: 'What happens',
                value: ruleActionTitle(_action),
                chevron: true,
                onTap: () => unawaited(_pickAction()),
              ),
              GroupRow(
                icon: Icons.hourglass_empty_rounded,
                title: 'Pause before opening',
                subtitle: _pause
                    ? 'Waits $_pauseSeconds seconds, then the rule runs'
                    : v.pauseSubtitle,
                trailing: LockinSwitch(
                  value: _pause,
                  onChanged: (val) => unawaited(_change(pause: val)),
                ),
              ),
              if (_pause)
                GroupRow(
                  icon: Icons.timer_outlined,
                  title: 'Pause length',
                  value: '$_pauseSeconds seconds',
                  chevron: true,
                  onTap: () => unawaited(_pickPause()),
                ),
              GroupRow(
                icon: Icons.people_outline_rounded,
                title: v.buddyTitle,
                subtitle: v.buddySubtitle,
                trailing: LockinSwitch(
                  value: _buddy,
                  onChanged: (val) => unawaited(_change(buddy: val)),
                ),
              ),
              GroupRow(
                icon: Icons.stop_circle_outlined,
                title: 'Stop media',
                subtitle: 'Pause playback when a new rule blocks an app',
                trailing: LockinSwitch(
                  value: _stopMedia,
                  onChanged: (val) => unawaited(_change(stopMedia: val)),
                ),
              ),
            ],
          ),
          const SectionLabel(text: 'Daily limits & installs'),
          LockinGroup(
            children: [
              GroupRow(
                icon: Icons.restart_alt_rounded,
                title: 'Usage resets',
                value: v.reset,
                chevron: true,
                onTap: widget.onReset ?? () {},
              ),
              GroupRow(
                icon: Icons.notifications_none_rounded,
                title: 'Warn before the limit',
                value: v.warn,
                chevron: true,
                onTap: widget.onWarn ?? () {},
              ),
              if (v.neverLimited.isNotEmpty)
                GroupRow(
                  icon: Icons.check_circle_outline_rounded,
                  title: 'Apps never limited',
                  subtitle: v.neverLimitedDetail.isEmpty
                      ? null
                      : v.neverLimitedDetail,
                  value: v.neverLimited,
                  chevron: true,
                  onTap: () {},
                ),
              GroupRow(
                icon: Icons.download_outlined,
                title: 'Hold new installs',
                subtitle: v.holdSubtitle,
                trailing: LockinSwitch(
                  value: _holdInstalls,
                  onChanged: (val) => unawaited(_change(holdInstalls: val)),
                ),
              ),
              if (v.waiting.isNotEmpty)
                GroupRow(
                  icon: Icons.inbox_outlined,
                  title: 'Waiting for review',
                  trailing: LockinPill(label: v.waiting, tone: LockinTone.info),
                  onTap: () {},
                ),
            ],
          ),
          SectionLabel(
            text: 'Strike suspension',
            trailing: _strike.enabled ? '$strikes strikes' : 'Off',
          ),
          _StrikeSuspensionSection(
            strike: _strike,
            onMutate: (mutate) => unawaited(_updateStrike(mutate)),
            onPickWindow: () => unawaited(
              _pickMinutes(
                'Strike counting window',
                _windowOptions,
                (p, m) => p.windowMinutes = m,
              ),
            ),
            onPickDuration: () => unawaited(
              _pickMinutes(
                'Suspension duration',
                _suspendOptions,
                (p, m) => p.suspendMinutes = m,
              ),
            ),
          ),
          if (v.note.isNotEmpty)
            MetaLine(icon: Icons.info_outline_rounded, text: v.note),
        ],
      ),
    );
  }
}
