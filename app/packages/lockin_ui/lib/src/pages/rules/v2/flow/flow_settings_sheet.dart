import 'package:flutter/material.dart';

import '../../../../colors.dart';
import '../../../../lockin_button.dart';
import '../../../../lockin_chip.dart';
import '../../../../lockin_switch.dart';
import '../../../../type.dart';
import '../models/rule_editor_metadata.dart';
import '../models/rule_flow_graph.dart';

/// Modal sheet for editing Flow-level metadata & settings in Advanced Flow mode:
/// title, enabled toggle, profile, device scope, exceptions, DNS blocking,
/// missing-input policy, custom explanation copy, and delete rule.
class FlowSettingsSheet extends StatefulWidget {
  const FlowSettingsSheet({
    super.key,
    required this.graph,
    required this.metadata,
    required this.onChanged,
    this.onDelete,
  });

  final RuleFlowGraph graph;
  final RuleEditorMetadata metadata;
  final ValueChanged<RuleFlowGraph> onChanged;
  final VoidCallback? onDelete;

  @override
  State<FlowSettingsSheet> createState() => _FlowSettingsSheetState();
}

class _FlowSettingsSheetState extends State<FlowSettingsSheet> {
  late RuleFlowGraph _graph;
  late final TextEditingController _titleCtrl;
  late final TextEditingController _headlineCtrl;
  late final TextEditingController _detailCtrl;
  late final TextEditingController _nextCtrl;

  @override
  void initState() {
    super.initState();
    _graph = widget.graph;
    _titleCtrl = TextEditingController(text: _graph.title);
    _headlineCtrl = TextEditingController(text: _graph.explanationHeadline);
    _detailCtrl = TextEditingController(text: _graph.explanationDetail);
    _nextCtrl = TextEditingController(text: _graph.explanationNext);
  }

  @override
  void dispose() {
    _titleCtrl.dispose();
    _headlineCtrl.dispose();
    _detailCtrl.dispose();
    _nextCtrl.dispose();
    super.dispose();
  }

  void _update(RuleFlowGraph next) {
    setState(() => _graph = next);
    widget.onChanged(next);
  }

  @override
  Widget build(BuildContext context) {
    final p = LockinPalette.of(context);
    final media = MediaQuery.of(context);
    final maxHeight = (media.size.height - media.viewPadding.top - 48).clamp(
      360.0,
      780.0,
    );

    return Padding(
      padding: EdgeInsets.only(
        top: media.viewPadding.top + 32,
        bottom: media.viewInsets.bottom,
      ),
      child: ConstrainedBox(
        constraints: BoxConstraints(maxHeight: maxHeight),
        child: Container(
          decoration: BoxDecoration(
            color: p.surface,
            borderRadius: const BorderRadius.vertical(top: Radius.circular(26)),
            border: Border(top: BorderSide(color: p.line)),
          ),
          child: SafeArea(
            top: false,
            child: Column(
              mainAxisSize: MainAxisSize.min,
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                Padding(
                  padding: const EdgeInsets.fromLTRB(20, 14, 12, 12),
                  child: Row(
                    children: [
                      Expanded(
                        child: Text(
                          'Flow Settings',
                          style: LockinType.hero(p).copyWith(fontSize: 20),
                        ),
                      ),
                      IconButton(
                        onPressed: () => Navigator.of(context).maybePop(),
                        icon: Icon(Icons.close_rounded, color: p.muted),
                      ),
                    ],
                  ),
                ),
                Divider(height: 1, color: p.line),
                Flexible(
                  child: ListView(
                    padding: const EdgeInsets.fromLTRB(20, 16, 20, 28),
                    children: [
                      _SectionHeader('RULE NAME'),
                      const SizedBox(height: 6),
                      TextField(
                        controller: _titleCtrl,
                        style: LockinType.body(p),
                        onChanged: (v) => _update(_graph.copyWith(title: v)),
                        decoration: _inputDec(p, 'Untitled Flow'),
                      ),
                      const SizedBox(height: 16),
                      _SwitchCard(
                        title: 'Rule enabled',
                        subtitle: widget.metadata.saveDisabled
                            ? 'Save this rule before turning it on.'
                            : _graph.enabled
                            ? 'Active when conditions match'
                            : 'Paused until you turn it on',
                        value: _graph.enabled,
                        onChanged: widget.metadata.saveDisabled
                            ? null
                            : (v) => _update(_graph.copyWith(enabled: v)),
                      ),
                      if (widget.metadata.profiles.isNotEmpty) ...[
                        const SizedBox(height: 16),
                        _SectionHeader('PROFILE'),
                        const SizedBox(height: 8),
                        Wrap(
                          spacing: 6,
                          runSpacing: 6,
                          children: [
                            LockinChip(
                              label: 'Always on',
                              dense: true,
                              selected: _graph.profileId.isEmpty,
                              onTap: () =>
                                  _update(_graph.copyWith(profileId: '')),
                            ),
                            for (final entry
                                in widget.metadata.profiles.entries)
                              LockinChip(
                                label: entry.value,
                                dense: true,
                                selected: _graph.profileId == entry.key,
                                onTap: () => _update(
                                  _graph.copyWith(profileId: entry.key),
                                ),
                              ),
                          ],
                        ),
                      ],
                      const SizedBox(height: 16),
                      _SectionHeader('DEVICE SCOPE'),
                      const SizedBox(height: 8),
                      Wrap(
                        spacing: 6,
                        runSpacing: 6,
                        children: [
                          for (final opt in const [
                            ('all', 'All devices'),
                            ('platforms', 'By platform'),
                            ('devices', 'Specific devices'),
                          ])
                            LockinChip(
                              label: opt.$2,
                              dense: true,
                              selected: _graph.deviceScopeMode == opt.$1,
                              onTap: () => _update(
                                _graph.copyWith(
                                  deviceScopeMode: opt.$1,
                                  deviceScopeIds: opt.$1 == 'platforms'
                                      ? const ['android']
                                      : const [],
                                ),
                              ),
                            ),
                        ],
                      ),
                      if (_graph.deviceScopeMode == 'platforms') ...[
                        const SizedBox(height: 8),
                        Wrap(
                          spacing: 6,
                          children: [
                            for (final plat in const [
                              ('android', 'Android'),
                              ('linux', 'Linux Desktop'),
                            ])
                              LockinChip(
                                label: plat.$2,
                                dense: true,
                                selected: _graph.deviceScopeIds.contains(
                                  plat.$1,
                                ),
                                onTap: () {
                                  final next = {..._graph.deviceScopeIds};
                                  if (!next.remove(plat.$1)) next.add(plat.$1);
                                  _update(
                                    _graph.copyWith(
                                      deviceScopeIds: next.toList(),
                                    ),
                                  );
                                },
                              ),
                          ],
                        ),
                      ],
                      if (_graph.deviceScopeMode == 'devices') ...[
                        const SizedBox(height: 8),
                        if (widget.metadata.devices.isEmpty)
                          Text(
                            'No synced devices listed yet.',
                            style: LockinType.small(p),
                          )
                        else
                          Wrap(
                            spacing: 6,
                            runSpacing: 6,
                            children: [
                              for (final d in widget.metadata.devices)
                                LockinChip(
                                  label: d.name,
                                  dense: true,
                                  selected: _graph.deviceScopeIds.contains(
                                    d.id,
                                  ),
                                  onTap: () {
                                    final next = {..._graph.deviceScopeIds};
                                    if (!next.remove(d.id)) next.add(d.id);
                                    _update(
                                      _graph.copyWith(
                                        deviceScopeIds: next.toList(),
                                      ),
                                    );
                                  },
                                ),
                            ],
                          ),
                      ],
                      const SizedBox(height: 16),
                      _SectionHeader('EXCEPTIONS (NEVER BLOCKED)'),
                      const SizedBox(height: 8),
                      if (_graph.exceptions.isNotEmpty) ...[
                        Wrap(
                          spacing: 6,
                          runSpacing: 6,
                          children: [
                            for (var i = 0; i < _graph.exceptions.length; i++)
                              LockinChip(
                                label: '${_graph.exceptions[i].label} ×',
                                dense: true,
                                selected: true,
                                onTap: () => _update(
                                  _graph.copyWith(
                                    exceptions: [..._graph.exceptions]
                                      ..removeAt(i),
                                  ),
                                ),
                              ),
                          ],
                        ),
                        const SizedBox(height: 8),
                      ],
                      if (widget.metadata.onPickTargets != null)
                        LockinButton(
                          label: _graph.exceptions.isEmpty
                              ? 'Add Exception Apps or Sites'
                              : 'Edit Exceptions (${_graph.exceptions.length})',
                          kind: LockinButtonKind.secondary,
                          onPressed: () async {
                            final picked = await widget.metadata.onPickTargets!(
                              _graph.exceptions,
                            );
                            if (picked != null) {
                              _update(_graph.copyWith(exceptions: picked));
                            }
                          },
                        ),
                      const SizedBox(height: 16),
                      _SwitchCard(
                        title: 'Website allowlist mode',
                        subtitle: 'Block every website except the hosts selected in this flow',
                        value: _graph.domainAllowlistMode,
                        onChanged: (v) =>
                            _update(_graph.copyWith(domainAllowlistMode: v)),
                      ),
                      const SizedBox(height: 10),
                      _SwitchCard(
                        title: 'Block sites at VPN DNS',
                        subtitle: 'Sinkhole matched hosts at DNS in addition to browser checks',
                        value: _graph.blockAtDns,
                        onChanged: (v) =>
                            _update(_graph.copyWith(blockAtDns: v)),
                      ),
                      const SizedBox(height: 16),
                      _SectionHeader('MISSING INPUT POLICY'),
                      const SizedBox(height: 8),
                      Wrap(
                        spacing: 6,
                        runSpacing: 6,
                        children: [
                          for (final opt in const [
                            ('unspecified', 'Default'),
                            ('hold', 'Hold affected'),
                            ('skip', 'Skip & report'),
                            ('lastTrusted', 'Last trusted'),
                          ])
                            LockinChip(
                              label: opt.$2,
                              dense: true,
                              selected: _graph.missingInputPolicy == opt.$1,
                              onTap: () => _update(
                                _graph.copyWith(missingInputPolicy: opt.$1),
                              ),
                            ),
                        ],
                      ),
                      const SizedBox(height: 16),
                      _SectionHeader('BLOCK SCREEN COPY (OPTIONAL)'),
                      const SizedBox(height: 6),
                      TextField(
                        controller: _headlineCtrl,
                        style: LockinType.body(p),
                        onChanged: (v) =>
                            _update(_graph.copyWith(explanationHeadline: v)),
                        decoration: _inputDec(
                          p,
                          'Headline (e.g. {target} is blocked)',
                        ),
                      ),
                      const SizedBox(height: 8),
                      TextField(
                        controller: _detailCtrl,
                        style: LockinType.body(p),
                        onChanged: (v) =>
                            _update(_graph.copyWith(explanationDetail: v)),
                        decoration: _inputDec(p, 'Detail line'),
                      ),
                      const SizedBox(height: 8),
                      TextField(
                        controller: _nextCtrl,
                        style: LockinType.body(p),
                        onChanged: (v) =>
                            _update(_graph.copyWith(explanationNext: v)),
                        decoration: _inputDec(
                          p,
                          'What happens next (e.g. Opens at {ends_at})',
                        ),
                      ),
                      if (widget.onDelete != null) ...[
                        const SizedBox(height: 22),
                        LockinButton(
                          label: 'Delete Rule',
                          kind: LockinButtonKind.danger,
                          onPressed: () {
                            Navigator.of(context).maybePop();
                            widget.onDelete!();
                          },
                        ),
                      ],
                    ],
                  ),
                ),
              ],
            ),
          ),
        ),
      ),
    );
  }

  InputDecoration _inputDec(LockinPalette p, String hint) => InputDecoration(
    hintText: hint,
    hintStyle: LockinType.small(p).copyWith(color: p.faint),
    filled: true,
    fillColor: p.surfaceHigh.withValues(alpha: 0.45),
    isDense: true,
    border: OutlineInputBorder(
      borderRadius: BorderRadius.circular(12),
      borderSide: BorderSide(color: p.line),
    ),
  );
}

class _SectionHeader extends StatelessWidget {
  const _SectionHeader(this.text);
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

class _SwitchCard extends StatelessWidget {
  const _SwitchCard({
    required this.title,
    required this.subtitle,
    required this.value,
    required this.onChanged,
  });

  final String title;
  final String subtitle;
  final bool value;
  final ValueChanged<bool>? onChanged;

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
