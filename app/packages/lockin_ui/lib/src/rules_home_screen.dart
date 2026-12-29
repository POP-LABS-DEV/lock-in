import 'dart:async';

import 'package:flutter/material.dart';

import 'colors.dart';
import 'lockin_bottom_nav.dart';
import 'lockin_button.dart';
import 'lockin_card.dart';
import 'lockin_header.dart';
import 'lockin_chip.dart';
import 'lockin_scaffold.dart';
import 'lockin_busy.dart';
import 'notice_banner.dart';
import 'pages/rules/rule_card_view.dart';
import 'rule_card.dart';
import 'type.dart';

class RulesHomeScreen extends StatefulWidget {
  const RulesHomeScreen({
    super.key,
    this.onTab,
    this.onCreate,
    this.onDraft,
    this.onEnabled,
    this.onOpen,
    this.rules = const [],
    this.onNight,
    this.onAlarms,
    this.onProfiles,
    this.onBlocking,
    this.onReview,
    this.onNetwork,
    this.onBrowsers,
    this.onDevices,
    this.onHealth,
    this.onSettings,
    this.onExtensions,
    this.onSync,
    this.syncing = false,
    this.notice,
    this.busy = false,
    this.profiles = const {},
    this.concealed = const {},
    this.revealed = const {},
    this.onReveal,
    this.protection,
    this.usageSummary,
    this.activeBlocks,
    this.updateBanner,
  });

  /// Filter chips by profile id. Only profiles the user made.
  final Map<String, String> profiles;

  /// Profiles whose rules stay off All and Night until [onReveal] succeeds.
  final Set<String> concealed;

  /// Concealed profiles unlocked in this session.
  final Set<String> revealed;

  /// Device unlock for a concealed profile. True shows that profile's chip.
  final Future<bool> Function(String id)? onReveal;

  final ValueChanged<LockinTab>? onTab;
  final VoidCallback? onCreate;
  final VoidCallback? onDraft;
  final void Function(String id, bool enabled)? onEnabled;
  final ValueChanged<String>? onOpen;
  final List<RuleCardView> rules;
  final VoidCallback? onNight;
  final VoidCallback? onAlarms;
  final VoidCallback? onProfiles;
  final VoidCallback? onBlocking;
  final VoidCallback? onReview;
  final VoidCallback? onNetwork;
  final VoidCallback? onBrowsers;
  final VoidCallback? onDevices;
  final VoidCallback? onHealth;
  final VoidCallback? onSettings;
  final VoidCallback? onExtensions;
  final VoidCallback? onSync;
  final bool syncing;
  final String? notice;
  final bool busy;

  /// The protection session, above the filters. Usually a `ProtectionStrip`.
  final Widget? protection;

  /// Optional compact usage snapshot card opening Review.
  final Widget? usageSummary;

  /// What is blocked right now. Omitted when nothing is blocked.
  final Widget? activeBlocks;

  /// Optional update available banner shown above protection strip.
  final Widget? updateBanner;

  @override
  State<RulesHomeScreen> createState() => _RulesHomeScreenState();
}

const allRulesFilter = '';
const nightRulesFilter = '#night';

/// Whether a rule card is on screen for [filter].
///
/// A concealed profile stays out of All and Night. Its chip lists rules only
/// after that profile is in [revealed].
bool ruleListed({
  required String profileId,
  required bool night,
  required String filter,
  Set<String> concealed = const <String>{},
  Set<String> revealed = const <String>{},
}) {
  final hidden = profileId.isNotEmpty && concealed.contains(profileId);
  if (filter == allRulesFilter || filter == nightRulesFilter) {
    if (hidden) return false;
    return filter == allRulesFilter || night;
  }
  if (profileId != filter) return false;
  return !hidden || revealed.contains(profileId);
}

class _RulesHomeScreenState extends State<RulesHomeScreen> {
  String _filter = allRulesFilter;
  final Map<String, bool> _enabled = {};

  @override
  void didUpdateWidget(RulesHomeScreen oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (!identical(oldWidget.rules, widget.rules)) _enabled.clear();
    if (_filter != allRulesFilter && !_filters.containsKey(_filter)) {
      _filter = allRulesFilter;
    }
    if (widget.concealed.contains(_filter) &&
        !widget.revealed.contains(_filter)) {
      _filter = allRulesFilter;
    }
  }

  /// Chips after All: the user's profiles, then Night when a rule runs at night.
  Map<String, String> get _filters => {
    ...widget.profiles,
    if (widget.rules.any(
      (rule) => ruleListed(
        profileId: rule.profileId,
        night: rule.night,
        filter: nightRulesFilter,
        concealed: widget.concealed,
      ),
    ))
      nightRulesFilter: 'Night',
  };

  bool _visible(RuleCardView rule) {
    return ruleListed(
      profileId: rule.profileId,
      night: rule.night,
      filter: _filter,
      concealed: widget.concealed,
      revealed: widget.revealed,
    );
  }

  void _select(String id) {
    final locked =
        widget.concealed.contains(id) && !widget.revealed.contains(id);
    if (!locked) {
      setState(() => _filter = id);
      return;
    }
    final reveal = widget.onReveal;
    if (reveal == null) return;
    unawaited(_reveal(id, reveal));
  }

  Future<void> _reveal(
    String id,
    Future<bool> Function(String id) reveal,
  ) async {
    final ok = await reveal(id);
    if (!ok || !mounted) return;
    setState(() => _filter = id);
  }

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final visible = widget.rules.where(_visible).toList();
    final filters = _filters;
    final notice = widget.notice;
    final protection = widget.protection;
    final usageSummary = widget.usageSummary;
    final activeBlocks = widget.activeBlocks;
    final updateBanner = widget.updateBanner;
    final onSync = widget.onSync;
    Widget content = LockinScaffold(
      title: 'Rules',
      tab: LockinTab.rules,
      onTab: widget.onTab,
      body: ListView(
        padding: const EdgeInsets.fromLTRB(20, 4, 20, 24),
        children: [
          if (updateBanner != null) ...[
            updateBanner,
            const SizedBox(height: 10),
          ],
          if (protection != null) ...[protection, const SizedBox(height: 10)],
          if (usageSummary != null || activeBlocks != null) ...[
            _summaryCluster(usageSummary, activeBlocks),
            const SizedBox(height: 16),
          ],
          if (notice != null && notice.isNotEmpty) ...[
            NoticeBanner(tone: NoticeTone.warning, message: notice),
            const SizedBox(height: 16),
          ],
          if (filters.isNotEmpty) ...[
            Wrap(
              spacing: 8,
              runSpacing: 8,
              children: [
                LockinChip(
                  label: 'All',
                  selected: _filter == allRulesFilter,
                  onTap: () => setState(() => _filter = allRulesFilter),
                ),
                for (final entry in filters.entries)
                  LockinChip(
                    label: entry.value,
                    selected: _filter == entry.key,
                    onTap: () => _select(entry.key),
                  ),
              ],
            ),
            const SizedBox(height: 16),
          ],
          SizedBox(
            width: double.infinity,
            child: LockinButton(
              label: 'Create rule',
              icon: Icons.add,
              onPressed: widget.onCreate ?? () {},
            ),
          ),
          ..._links(),
          const SizedBox(height: 14),
          if (widget.busy)
            const SizedBox(
              height: 180,
              child: LockinBusy(label: 'Loading rules.'),
            )
          else if (visible.isEmpty)
            Text(
              widget.rules.isEmpty
                  ? 'No rules yet.'
                  : 'No rules in this filter.',
              style: LockinType.body(palette),
            ),
          for (var i = 0; i < visible.length; i++) ...[
            if (i > 0) const SizedBox(height: 10),
            RuleCard(
              tag: visible[i].tag.isEmpty ? 'Rule' : visible[i].tag,
              tone: visible[i].tone,
              status: visible[i].status,
              title: visible[i].title,
              summary: visible[i].summary,
              details: visible[i].details,
              enabled: _enabled[visible[i].id] ?? visible[i].enabled,
              onTap: widget.onOpen == null
                  ? null
                  : () => widget.onOpen!(visible[i].id),
              onEnabled: (value) {
                final id = visible[i].id;
                setState(() => _enabled[id] = value);
                widget.onEnabled?.call(id, value);
              },
              meter: visible[i].meter,
              meterLabel: visible[i].meterLabel,
              meterTrailing: visible[i].meterTrailing,
              warning: visible[i].warning,
              pending: visible[i].pending,
              rearmLabel: visible[i].rearmLabel,
            ),
          ],
        ],
      ),
    );
    if (onSync != null) {
      content = LockinSyncButton(
        onPressed: onSync,
        syncing: widget.syncing,
        child: content,
      );
    }
    return LockinExtensionsButton(
      onPressed: widget.onExtensions ?? () {},
      child: content,
    );
  }

  Widget _summaryCluster(Widget? usageSummary, Widget? activeBlocks) {
    if (usageSummary != null && activeBlocks != null) {
      return LayoutBuilder(
        builder: (context, constraints) {
          if (constraints.maxWidth >= 680) {
            return IntrinsicHeight(
              child: Row(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  Expanded(child: usageSummary),
                  const SizedBox(width: 12),
                  Expanded(child: activeBlocks),
                ],
              ),
            );
          }
          return Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [usageSummary, const SizedBox(height: 10), activeBlocks],
          );
        },
      );
    }
    return usageSummary ?? activeBlocks!;
  }

  List<Widget> _links() {
    final items =
        <
          ({
            IconData icon,
            String title,
            String subtitle,
            LockinTone tone,
            VoidCallback? onTap,
          })
        >[
          if (widget.onNetwork != null)
            (
              icon: Icons.vpn_lock_outlined,
              title: 'VPN',
              subtitle: 'VPN upstreams and site blocks',
              tone: LockinTone.info,
              onTap: widget.onNetwork,
            ),
          if (widget.onDraft != null)
            (
              icon: Icons.edit_outlined,
              title: 'Draft from a sentence',
              subtitle: 'The drafter proposes a rule. You save it.',
              tone: LockinTone.accent,
              onTap: widget.onDraft,
            ),
          if (widget.onNight != null)
            (
              icon: Icons.nightlight_outlined,
              title: 'Night',
              subtitle: 'Lights out, wake, and what is allowed at night',
              tone: LockinTone.accent,
              onTap: widget.onNight,
            ),
          if (widget.onAlarms != null)
            (
              icon: Icons.alarm_rounded,
              title: 'Alarms',
              subtitle: 'Reminders that ring until you act',
              tone: LockinTone.accent,
              onTap: widget.onAlarms,
            ),
          if (widget.onProfiles != null)
            (
              icon: Icons.layers_outlined,
              title: 'Profiles',
              subtitle: 'Rules that turn on together',
              tone: LockinTone.accent,
              onTap: widget.onProfiles,
            ),
          if (widget.onBlocking != null)
            (
              icon: Icons.block,
              title: 'Blocking',
              subtitle: 'Defaults for new rules and new installs',
              tone: LockinTone.accent,
              onTap: widget.onBlocking,
            ),
          if (widget.onReview != null)
            (
              icon: Icons.calendar_view_week_outlined,
              title: 'Review',
              subtitle: "This week's blocks, grants, and time",
              tone: LockinTone.accent,
              onTap: widget.onReview,
            ),
          if (widget.onBrowsers != null)
            (
              icon: Icons.language_rounded,
              title: 'Browsers',
              subtitle: 'Managed policies and extension',
              tone: LockinTone.accent,
              onTap: widget.onBrowsers,
            ),
          if (widget.onDevices != null)
            (
              icon: Icons.devices_outlined,
              title: 'Devices',
              subtitle: 'Link a phone and sync rules',
              tone: LockinTone.accent,
              onTap: widget.onDevices,
            ),
          if (widget.onHealth != null)
            (
              icon: Icons.monitor_heart_outlined,
              title: 'Health',
              subtitle: 'Check daemon and shield status',
              tone: LockinTone.ok,
              onTap: widget.onHealth,
            ),
          if (widget.onSettings != null)
            (
              icon: Icons.tune_rounded,
              title: 'Settings',
              subtitle: 'Protection, network, and app options',
              tone: LockinTone.accent,
              onTap: widget.onSettings,
            ),
        ];
    if (items.isEmpty) return const [];
    final palette = LockinPalette.of(context);
    return [
      const SizedBox(height: 12),
      LayoutBuilder(
        builder: (context, constraints) {
          final wide = constraints.maxWidth >= 600;
          final columns = switch ((wide, items.length)) {
            (_, 1) => 1,
            (true, 8) => 4,
            (true, final n) when n >= 3 && n != 4 => 3,
            _ => 2,
          };
          final rows = <Widget>[];
          for (var i = 0; i < items.length; i += columns) {
            if (i > 0) rows.add(const SizedBox(height: 8));
            rows.add(
              IntrinsicHeight(
                child: Row(
                  crossAxisAlignment: CrossAxisAlignment.stretch,
                  children: [
                    for (var col = 0; col < columns; col++) ...[
                      if (col > 0) const SizedBox(width: 8),
                      Expanded(
                        child: i + col < items.length
                            ? _QuickToolTile(
                                palette: palette,
                                item: items[i + col],
                              )
                            : const SizedBox.shrink(),
                      ),
                    ],
                  ],
                ),
              ),
            );
          }
          return Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: rows,
          );
        },
      ),
    ];
  }
}

class _QuickToolTile extends StatelessWidget {
  const _QuickToolTile({required this.palette, required this.item});

  final LockinPalette palette;
  final ({
    IconData icon,
    String title,
    String subtitle,
    LockinTone tone,
    VoidCallback? onTap,
  })
  item;

  @override
  Widget build(BuildContext context) {
    final tintColor = palette.tone(item.tone);
    return LockinCard(
      onTap: item.onTap,
      padding: const EdgeInsets.fromLTRB(12, 10, 12, 10),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Row(
            children: [
              Container(
                width: 26,
                height: 26,
                decoration: BoxDecoration(
                  color: palette.tint(tintColor, 0.14),
                  borderRadius: BorderRadius.circular(7),
                ),
                alignment: Alignment.center,
                child: Icon(item.icon, size: 15, color: tintColor),
              ),
              const SizedBox(width: 8),
              Expanded(
                child: Text(
                  item.title,
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: LockinType.title(palette).copyWith(
                    fontSize: 13.5,
                    fontWeight: FontWeight.w700,
                    height: 1.2,
                  ),
                ),
              ),
            ],
          ),
          const SizedBox(height: 5),
          Text(
            item.subtitle,
            maxLines: 2,
            overflow: TextOverflow.ellipsis,
            style: LockinType.small(palette)
                .copyWith(fontSize: 11.5, height: 1.28),
          ),
        ],
      ),
    );
  }
}
