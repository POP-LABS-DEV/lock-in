import 'package:flutter/material.dart';

import '../../app_picker.dart';
import '../../colors.dart';
import '../../lockin_card.dart';
import '../../lockin_chip.dart';
import '../../lockin_group.dart';
import '../../lockin_list.dart';
import '../../lockin_pill.dart';
import '../../lockin_scaffold.dart';
import '../../lockin_switch.dart';
import '../../lockin_text_field.dart';
import '../../notice_banner.dart';
import '../../section_label.dart';
import '../../settings_row.dart';
import '../../type.dart';
import 'network_views.dart';
import 'vpn_hop_chain_card.dart';
import 'vpn_power_footer.dart';

const _demandModes = <(String, String, String)>[
  ('always', 'Always', 'Tunnel stays active on every connection.'),
  ('wifi_only', 'Wi-Fi only', 'Connects automatically only when on Wi-Fi.'),
  (
    'unmetered_only',
    'Unmetered',
    'Connects only on unmetered Wi-Fi or Ethernet.',
  ),
  ('never', 'Never', 'Manual control only; never auto-connects.'),
  (
    'ssid_allow',
    'Named networks',
    'Connects only on the Wi-Fi networks listed below.',
  ),
];

String _splitLabel(String route) {
  if (route == 'excluded') return 'Bypass';
  if (route == 'included') return 'Include only';
  return 'Through';
}

LockinTone _splitTone(String route) {
  if (route == 'excluded') return LockinTone.accent;
  if (route == 'included') return LockinTone.info;
  return LockinTone.ok;
}

class TunnelSettingsScreen extends StatefulWidget {
  const TunnelSettingsScreen({
    super.key,
    required this.view,
    this.notice,
    this.isDesktop = false,
    this.onBack,
    this.onSplit,
    this.onDomainAllow,
    this.onLanBypass,
    this.onHops,
    this.onDemand,
    this.onVpnMode,
    this.onAddPackage,
    this.onTurnOn,
    this.onTurnOff,
  });

  final TunnelSettingsView view;
  final String? notice;
  final bool isDesktop;
  final VoidCallback? onBack;
  final void Function(SplitApp app)? onSplit;
  final void Function(bool enabled, List<String> names)? onDomainAllow;
  final ValueChanged<bool>? onLanBypass;
  final ValueChanged<List<String>>? onHops;
  final void Function(String mode, List<String> ssids)? onDemand;
  final ValueChanged<String>? onVpnMode;
  final void Function(String packageName, String route)? onAddPackage;
  final VoidCallback? onTurnOn;
  final VoidCallback? onTurnOff;

  @override
  State<TunnelSettingsScreen> createState() => _TunnelSettingsScreenState();
}

class _TunnelSettingsScreenState extends State<TunnelSettingsScreen> {
  final _domain = TextEditingController();
  final _package = TextEditingController();
  final _ssid = TextEditingController();
  String _routeFilter = 'all';
  String? _draftEntryHopId;

  @override
  void dispose() {
    _domain.dispose();
    _package.dispose();
    _ssid.dispose();
    super.dispose();
  }

  void _addDomain() {
    final name = _domain.text.trim();
    if (name.isEmpty) return;
    _domain.clear();
    widget.onDomainAllow?.call(widget.view.domainAllow, [
      ...widget.view.domains,
      name,
    ]);
  }

  void _addSsid() {
    final name = _ssid.text.trim();
    if (name.isEmpty) return;
    _ssid.clear();
    widget.onDemand?.call(widget.view.onDemand, [...widget.view.ssids, name]);
  }

  void _addPackage(String route) {
    final name = _package.text.trim();
    if (name.isEmpty) return;
    _package.clear();
    widget.onAddPackage?.call(name, route);
  }

  List<HopStop> get _displayHops {
    if (widget.view.hops.isNotEmpty) return widget.view.hops;
    final draftId = _draftEntryHopId;
    if (draftId == null) return const [];
    for (final t in widget.view.availableHops) {
      if (t.id == draftId) {
        return [HopStop(id: t.id, name: t.name, protocol: t.protocol)];
      }
    }
    return const [];
  }

  void _moveHop(int index) {
    final hops = _displayHops;
    if (hops.length < 2) return;
    final ids = [for (final hop in hops) hop.id];
    final moved = ids.removeAt(index);
    ids.insert((index + 1) % ids.length, moved);
    widget.onHops?.call(ids);
  }

  void _addHop(String id) {
    final hops = _displayHops;
    if (hops.isEmpty) {
      setState(() => _draftEntryHopId = id);
      return;
    }
    final ids = [for (final hop in hops) hop.id, id];
    setState(() => _draftEntryHopId = null);
    widget.onHops?.call(ids);
  }

  void _removeHop(int index) {
    final hops = _displayHops;
    if (index < 0 || index >= hops.length) return;
    if (widget.view.hops.isEmpty) {
      setState(() => _draftEntryHopId = null);
      return;
    }
    final ids = [for (final hop in hops) hop.id]..removeAt(index);
    setState(() => _draftEntryHopId = null);
    widget.onHops?.call(ids.length < 2 ? const [] : ids);
  }

  void _clearHops() {
    setState(() => _draftEntryHopId = null);
    if (widget.view.hops.isNotEmpty) {
      widget.onHops?.call(const []);
    }
  }

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final view = widget.view;
    final note = view.appsNote;
    final notice = widget.notice;
    final power = view.power;
    final visibleApps = _routeFilter == 'all'
        ? view.apps
        : [
            for (final app in view.apps)
              if (app.route == _routeFilter) app,
          ];
    final bypassedCount = view.apps.where((a) => a.route == 'excluded').length;
    final includedCount = view.apps.where((a) => a.route == 'included').length;
    final demandHint = _demandModes
        .firstWhere(
          (m) => m.$1 == view.onDemand,
          orElse: () => _demandModes.first,
        )
        .$3;

    return LockinScaffold(
      title: 'Tunnel',
      onBack: widget.onBack,
      footer: power == null
          ? null
          : VpnPowerFooter(
              power: power,
              onTurnOn: widget.onTurnOn,
              onTurnOff: widget.onTurnOff,
            ),
      body: LockinList(
        children: [
          if (notice != null)
            NoticeBanner(message: notice, tone: NoticeTone.info),
          if (note != null)
            NoticeBanner(message: note, tone: NoticeTone.warning),
          const SectionLabel(text: 'Mode'),
          VpnModeSelector(selected: view.vpnMode, onChanged: widget.onVpnMode),
          const SectionLabel(text: 'Path & Security'),
          LockinGroup(
            children: [
              GroupRow(
                icon: Icons.router_outlined,
                tone: view.lanBypass ? LockinTone.accent : LockinTone.neutral,
                title: 'LAN bypass',
                subtitle: 'Private addresses go straight out',
                trailing: LockinSwitch(
                  value: view.lanBypass,
                  onChanged: widget.onLanBypass,
                ),
              ),
              if (view.lockdownLabel != null)
                GroupRow(
                  icon: Icons.lock_outline_rounded,
                  tone: view.lockdownLabel == 'On'
                      ? LockinTone.ok
                      : LockinTone.neutral,
                  title: 'Lockdown',
                  value: view.lockdownLabel,
                ),
            ],
          ),
          SectionLabel(
            text: 'Split Tunneling',
            trailing: bypassedCount > 0 || includedCount > 0
                ? _splitSummary(bypassedCount, includedCount)
                : '${view.apps.length} apps',
          ),
          if (view.apps.isNotEmpty)
            Wrap(
              spacing: 8,
              runSpacing: 8,
              children: [
                LockinChip(
                  label: 'All (${view.apps.length})',
                  selected: _routeFilter == 'all',
                  onTap: () => setState(() => _routeFilter = 'all'),
                ),
                LockinChip(
                  label:
                      'Through (${view.apps.length - bypassedCount - includedCount})',
                  selected: _routeFilter == 'tunnel',
                  onTap: () => setState(() => _routeFilter = 'tunnel'),
                ),
                if (bypassedCount > 0)
                  LockinChip(
                    label: 'Bypass ($bypassedCount)',
                    selected: _routeFilter == 'excluded',
                    onTap: () => setState(() => _routeFilter = 'excluded'),
                  ),
                if (includedCount > 0)
                  LockinChip(
                    label: 'Include ($includedCount)',
                    selected: _routeFilter == 'included',
                    onTap: () => setState(() => _routeFilter = 'included'),
                  ),
              ],
            ),
          AppPicker(
            apps: [
              for (final app in visibleApps)
                PickedApp(
                  packageName: app.packageName,
                  label: app.label,
                  image: app.image,
                ),
            ],
            trailing: (picked) {
              var route = 'tunnel';
              for (final app in view.apps) {
                if (app.packageName == picked.packageName) route = app.route;
              }
              return LockinPill(
                label: _splitLabel(route),
                tone: _splitTone(route),
              );
            },
            onToggle: widget.onSplit == null
                ? null
                : (picked) {
                    for (final app in view.apps) {
                      if (app.packageName != picked.packageName) continue;
                      widget.onSplit!(app);
                      return;
                    }
                  },
          ),
          if (note != null) ...[
            LockinTextField(
              controller: _package,
              hint: widget.isDesktop ? 'App or binary name' : 'Package name',
              minLines: 1,
            ),
            SettingsRow(
              icon: Icons.arrow_outward,
              title: widget.isDesktop
                  ? 'Bypass this app'
                  : 'Bypass this package',
              subtitle: 'It goes straight out',
              onTap: () => _addPackage('excluded'),
            ),
          ],
          SectionLabel(
            text: 'Domains',
            trailing: view.domains.isEmpty ? null : '${view.domains.length}',
          ),
          LockinCard(
            padding: const EdgeInsets.all(14),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                Row(
                  children: [
                    Icon(
                      Icons.language_rounded,
                      size: 20,
                      color: view.domainAllow ? palette.accent : palette.muted,
                    ),
                    const SizedBox(width: 12),
                    Expanded(
                      child: Column(
                        crossAxisAlignment: CrossAxisAlignment.start,
                        children: [
                          Text(
                            'Domain allow list',
                            style: LockinType.title(palette)
                                .copyWith(fontSize: 15),
                          ),
                          const SizedBox(height: 2),
                          Text(
                            'Only these names go through',
                            style: LockinType.small(palette),
                          ),
                        ],
                      ),
                    ),
                    LockinSwitch(
                      value: view.domainAllow,
                      onChanged: (enabled) =>
                          widget.onDomainAllow?.call(enabled, view.domains),
                    ),
                  ],
                ),
                if (view.domains.isNotEmpty) ...[
                  const SizedBox(height: 12),
                  Divider(height: 1, color: palette.line),
                  const SizedBox(height: 12),
                  Wrap(
                    spacing: 8,
                    runSpacing: 8,
                    children: [
                      for (final name in view.domains)
                        LockinChip(
                          label: name,
                          selected: view.domainAllow,
                          onRemove: widget.onDomainAllow == null
                              ? null
                              : () => widget.onDomainAllow!(view.domainAllow, [
                                  for (final item in view.domains)
                                    if (item != name) item,
                                ]),
                        ),
                    ],
                  ),
                ],
                const SizedBox(height: 12),
                _InlineAddRow(
                  controller: _domain,
                  hint: 'Add a domain',
                  buttonLabel: 'Add',
                  onAdd: _addDomain,
                ),
              ],
            ),
          ),
          SectionLabel(
            text: 'Multi-Hop Route',
            trailing: _displayHops.isEmpty
                ? null
                : (_displayHops.length == 1
                      ? 'Pick exit hop'
                      : '${_displayHops.length} hops'),
          ),
          VpnHopChainCard(
            hops: _displayHops,
            availableHops: view.availableHops,
            isDesktop: widget.isDesktop,
            onMoveHop: widget.onHops == null ? null : _moveHop,
            onAddHop: widget.onHops == null ? null : _addHop,
            onRemoveHop: widget.onHops == null ? null : _removeHop,
            onClearHops: widget.onHops == null ? null : _clearHops,
          ),
          const SectionLabel(text: 'On Demand'),
          LockinCard(
            padding: const EdgeInsets.all(14),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                Wrap(
                  spacing: 8,
                  runSpacing: 8,
                  children: [
                    for (final mode in _demandModes)
                      LockinChip(
                        label: mode.$2,
                        selected: view.onDemand == mode.$1,
                        onTap: widget.onDemand == null
                            ? null
                            : () => widget.onDemand!(mode.$1, view.ssids),
                      ),
                  ],
                ),
                const SizedBox(height: 10),
                Text(demandHint, style: LockinType.small(palette)),
                if (view.onDemand == 'ssid_allow') ...[
                  const SizedBox(height: 12),
                  Divider(height: 1, color: palette.line),
                  const SizedBox(height: 12),
                  if (view.ssids.isNotEmpty) ...[
                    Wrap(
                      spacing: 8,
                      runSpacing: 8,
                      children: [
                        for (final name in view.ssids)
                          LockinChip(
                            label: name,
                            selected: true,
                            onRemove: widget.onDemand == null
                                ? null
                                : () => widget.onDemand!(view.onDemand, [
                                    for (final item in view.ssids)
                                      if (item != name) item,
                                  ]),
                          ),
                      ],
                    ),
                    const SizedBox(height: 10),
                  ],
                  _InlineAddRow(
                    controller: _ssid,
                    hint: 'Network name (SSID)',
                    buttonLabel: 'Add',
                    onAdd: _addSsid,
                  ),
                ],
              ],
            ),
          ),
        ],
      ),
    );
  }

  String _splitSummary(int bypassed, int included) {
    final parts = <String>[];
    if (bypassed > 0) parts.add('$bypassed bypass');
    if (included > 0) parts.add('$included include');
    return parts.join(' · ');
  }
}

class _InlineAddRow extends StatelessWidget {
  const _InlineAddRow({
    required this.controller,
    required this.hint,
    required this.buttonLabel,
    required this.onAdd,
  });

  final TextEditingController controller;
  final String hint;
  final String buttonLabel;
  final VoidCallback onAdd;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    return Row(
      children: [
        Expanded(
          child: LockinTextField(
            controller: controller,
            hint: hint,
            minLines: 1,
            maxLines: 1,
            onSubmitted: (_) => onAdd(),
          ),
        ),
        const SizedBox(width: 8),
        Material(
          color: palette.tint(palette.accent, 0.16),
          shape: RoundedRectangleBorder(
            borderRadius: BorderRadius.circular(LockinRadius.control),
            side: BorderSide(color: palette.accent.withValues(alpha: 0.45)),
          ),
          clipBehavior: Clip.antiAlias,
          child: InkWell(
            onTap: onAdd,
            child: Padding(
              padding: const EdgeInsets.symmetric(horizontal: 14, vertical: 14),
              child: Row(
                mainAxisSize: MainAxisSize.min,
                children: [
                  Icon(Icons.add_rounded, size: 17, color: palette.accent),
                  const SizedBox(width: 4),
                  Text(
                    buttonLabel,
                    style: LockinType.small(palette).copyWith(
                      color: palette.accent,
                      fontWeight: FontWeight.w700,
                    ),
                  ),
                ],
              ),
            ),
          ),
        ),
      ],
    );
  }
}
