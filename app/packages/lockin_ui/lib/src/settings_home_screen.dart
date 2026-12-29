import 'package:flutter/material.dart';

import 'colors.dart';
import 'lockin_bottom_nav.dart';
import 'lockin_scaffold.dart';
import 'lockin_search_field.dart';
import 'section_label.dart';
import 'settings_row.dart';
import 'status_banner.dart';
import 'type.dart';

class SettingsHomeRow {
  const SettingsHomeRow({
    required this.icon,
    required this.title,
    this.section,
    this.subtitle,
    this.badge,
    this.onTap,
  });

  final IconData icon;
  final String title;

  /// Section header drawn above the first row that carries it.
  final String? section;
  final String? subtitle;
  final String? badge;
  final VoidCallback? onTap;
}

class SettingsHomeScreen extends StatefulWidget {
  const SettingsHomeScreen({
    super.key,
    this.onTab,
    this.onStatus,
    this.pill = 'Locked',
    this.statusTitle = 'Protection on',
    this.statusBadge = 'Active',
    this.stats = defaultSettingsStats,
    this.footerIcon = Icons.nightlight_outlined,
    this.footer = 'Night starts at 9:00 pm',
    this.footerTrailing = 'Scheduled',
    this.rows = defaultSettingsRows,
  });

  final ValueChanged<LockinTab>? onTab;
  final VoidCallback? onStatus;
  final String? pill;
  final String statusTitle;
  final String? statusBadge;
  final List<StatusStat> stats;
  final IconData? footerIcon;
  final String? footer;
  final String? footerTrailing;
  final List<SettingsHomeRow> rows;

  @override
  State<SettingsHomeScreen> createState() => _SettingsHomeScreenState();
}

const defaultSettingsStats = <StatusStat>[
  StatusStat(label: 'Device status', value: 'Device owner on'),
  StatusStat(label: 'Active shields', value: '4 rules active', highlight: true),
];

const defaultSettingsRows = <SettingsHomeRow>[
  SettingsHomeRow(
    section: 'Protection',
    icon: Icons.shield_outlined,
    title: 'Device Protection',
    subtitle: 'Settings blocked, installs frozen',
  ),
  SettingsHomeRow(
    icon: Icons.vpn_lock_outlined,
    title: 'Network',
    subtitle: 'VPN and site blocks',
  ),
  SettingsHomeRow(
    icon: Icons.language_rounded,
    title: 'Browsers and Links',
    subtitle: 'Lock-In is the default browser',
    badge: 'Default',
  ),
  SettingsHomeRow(
    section: 'Account',
    icon: Icons.person_outline,
    title: 'Account',
    subtitle: 'This phone on the relay',
  ),
  SettingsHomeRow(
    icon: Icons.devices_outlined,
    title: 'Other Devices',
    subtitle: 'Link a phone, sync, and move a key',
  ),
  SettingsHomeRow(
    icon: Icons.power_settings_new_rounded,
    title: 'Turn Off',
    subtitle: 'Waits out the delay',
  ),
];

class _SettingsHomeScreenState extends State<SettingsHomeScreen> {
  String _query = '';

  bool _matches(SettingsHomeRow row) {
    final query = _query.trim().toLowerCase();
    if (query.isEmpty) return true;
    final subtitle = row.subtitle ?? '';
    return row.title.toLowerCase().contains(query) ||
        subtitle.toLowerCase().contains(query);
  }

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final searching = _query.trim().isNotEmpty;
    final rows = widget.rows.where(_matches).toList();
    final badge = widget.statusBadge;
    return LockinScaffold(
      title: 'Settings',
      pill: widget.pill,
      tab: LockinTab.settings,
      onTab: widget.onTab,
      body: ListView(
        padding: const EdgeInsets.fromLTRB(20, 4, 20, 24),
        children: [
          GestureDetector(
            onTap: widget.onStatus,
            behavior: HitTestBehavior.opaque,
            child: StatusBanner(
              title: widget.statusTitle,
              badge: badge,
              stats: widget.stats,
              footerIcon: widget.footerIcon,
              footer: widget.footer,
              footerTrailing: widget.footerTrailing,
            ),
          ),
          const SizedBox(height: 16),
          LockinSearchField(
            hint: 'Search settings',
            onChanged: (value) => setState(() => _query = value),
          ),
          const SizedBox(height: 16),
          if (rows.isEmpty)
            Text(
              'Nothing in settings matches that.',
              style: LockinType.body(palette),
            )
          else
            for (var i = 0; i < rows.length; i++) ...[
              // A search mixes the sections, so the headers only show unfiltered.
              if (!searching && _startsSection(rows, i)) ...[
                if (i > 0) const SizedBox(height: 18),
                SectionLabel(text: rows[i].section!),
                const SizedBox(height: 10),
              ] else if (i > 0)
                const SizedBox(height: 10),
              SettingsRow(
                icon: rows[i].icon,
                title: rows[i].title,
                subtitle: rows[i].subtitle,
                badge: rows[i].badge,
                chevron: true,
                onTap: rows[i].onTap,
              ),
            ],
        ],
      ),
    );
  }

  bool _startsSection(List<SettingsHomeRow> rows, int index) {
    final section = rows[index].section;
    if (section == null) return false;
    return index == 0 || rows[index - 1].section != section;
  }
}
