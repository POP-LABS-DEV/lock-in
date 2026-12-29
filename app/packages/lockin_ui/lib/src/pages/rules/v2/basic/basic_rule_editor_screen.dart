import 'package:flutter/material.dart';

import '../../../../colors.dart';
import '../../../../lockin_button.dart';
import '../../../../lockin_card.dart';
import '../../../../lockin_chip.dart';
import '../../../../lockin_switch.dart';
import '../../../../type.dart';
import '../../pending_edit_banner.dart';
import '../models/basic_rule_model.dart';
import '../models/rule_editor_metadata.dart';
import '../rules_mode_switcher.dart';
import 'basic_action_card.dart';
import 'basic_conditions_card.dart';
import 'basic_targets_card.dart';

/// Spacious, full-featured Basic Rule Editor matching Lock-In's Rules Home visual DNA.
class BasicRuleEditorScreen extends StatefulWidget {
  const BasicRuleEditorScreen({
    super.key,
    required this.initialModel,
    this.metadata = const RuleEditorMetadata(),
    this.onBack,
    this.onSave,
    this.saveLabel,
    this.onSimulate,
    this.onAskAi,
    this.onSwitchToAdvanced,
    this.onSwitchToCode,
    this.onAddTarget,
    this.onAddCondition,
    this.onEditTargets,
    this.onEditConditions,
    this.onPickAlarmTone,
    this.onDelete,
    this.pendingSentence,
    this.pendingNotice,
    this.onDiscardPending,
    this.onCompletePending,
  });

  final BasicRuleModel initialModel;
  final RuleEditorMetadata metadata;
  final VoidCallback? onBack;
  final ValueChanged<BasicRuleModel>? onSave;

  /// Bottom button label. Defaults to Save Rule.
  final String? saveLabel;
  final ValueChanged<BasicRuleModel>? onSimulate;
  final ValueChanged<BasicRuleModel Function()>? onAskAi;
  final ValueChanged<BasicRuleModel>? onSwitchToAdvanced;
  final ValueChanged<BasicRuleModel>? onSwitchToCode;
  final VoidCallback? onAddTarget;
  final VoidCallback? onAddCondition;
  final Future<BasicRuleModel?> Function(BasicRuleModel)? onEditTargets;
  final Future<BasicRuleModel?> Function(BasicRuleModel)? onEditConditions;
  final VoidCallback? onPickAlarmTone;
  final VoidCallback? onDelete;

  /// Waiting change for this rule. Shown with [onDiscardPending].
  final String? pendingSentence;

  /// Discard refusal shown inside the pending card.
  final String? pendingNotice;
  final VoidCallback? onDiscardPending;
  final VoidCallback? onCompletePending;

  @override
  State<BasicRuleEditorScreen> createState() => _BasicRuleEditorScreenState();
}

class _BasicRuleEditorScreenState extends State<BasicRuleEditorScreen> {
  late BasicRuleModel _model;
  late final TextEditingController _titleController;
  late final TextEditingController _intentionController;

  @override
  void initState() {
    super.initState();
    _model = widget.initialModel;
    _titleController = TextEditingController(text: _model.title);
    _intentionController = TextEditingController(text: _model.intention);
  }

  @override
  void didUpdateWidget(covariant BasicRuleEditorScreen oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (widget.initialModel != oldWidget.initialModel) {
      _model = widget.initialModel;
      if (_titleController.text != _model.title) {
        _titleController.text = _model.title;
      }
      if (_intentionController.text != _model.intention) {
        _intentionController.text = _model.intention;
      }
    }
  }

  @override
  void dispose() {
    _titleController.dispose();
    _intentionController.dispose();
    super.dispose();
  }

  Future<void> _edit(
    Future<BasicRuleModel?> Function(BasicRuleModel) picker,
  ) async {
    final before = _model;
    final updated = await picker(before);
    if (mounted && identical(before, _model) && updated != null) {
      setState(() => _model = updated);
    }
  }

  void _toggleSurface(String targetId, String surface) {
    setState(() {
      _model = _model.copyWith(
        targets: [
          for (final t in _model.targets)
            if (t.id == targetId)
              t.copyWith(
                inAppBlocking: true,
                selectedSurfaces: t.selectedSurfaces.contains(surface)
                    ? t.selectedSurfaces.where((s) => s != surface).toList()
                    : [...t.selectedSurfaces, surface],
              )
            else
              t,
        ],
      );
    });
  }

  void _setInAppBlocking(String targetId, bool enabled) {
    setState(() {
      _model = _model.copyWith(
        targets: [
          for (final target in _model.targets)
            if (target.id == targetId)
              target.copyWith(
                inAppBlocking: enabled,
                selectedSurfaces: enabled ? target.selectedSurfaces : const [],
              )
            else
              target,
        ],
      );
    });
  }

  void _setSurfaces(String targetId, List<String> surfaces) {
    setState(() {
      _model = _model.copyWith(
        targets: [
          for (final target in _model.targets)
            if (target.id == targetId)
              target.copyWith(inAppBlocking: true, selectedSurfaces: surfaces)
            else
              target,
        ],
      );
    });
  }

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final isWide = MediaQuery.sizeOf(context).width >= 840;
    final profiles = widget.metadata.profiles;

    Widget body = ListView(
      padding: const EdgeInsets.fromLTRB(20, 10, 20, 28),
      children: [
        if (widget.onDiscardPending != null) ...[
          PendingEditBanner(
            sentence: widget.pendingSentence ?? '',
            notice: widget.pendingNotice,
            onDiscard: widget.onDiscardPending,
            onComplete: widget.onCompletePending,
          ),
          const SizedBox(height: 16),
        ],
        RulesModeSwitcher(
          isAdvanced: false,
          mode: widget.onSwitchToCode != null ? RuleEditorMode.basic : null,
          onModeChanged: widget.onSwitchToCode != null
              ? (next) {
                  if (next == RuleEditorMode.flow) {
                    widget.onSwitchToAdvanced?.call(_model);
                  } else if (next == RuleEditorMode.code) {
                    widget.onSwitchToCode?.call(_model);
                  }
                }
              : null,
          onChanged: (adv) {
            if (adv) widget.onSwitchToAdvanced?.call(_model);
          },
        ),
        const SizedBox(height: 16),
        LockinCard(
          padding: const EdgeInsets.fromLTRB(18, 16, 18, 16),
          glow: palette.accent,
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              TextField(
                controller: _titleController,
                style: LockinType.hero(palette).copyWith(fontSize: 21),
                onChanged: (v) =>
                    setState(() => _model = _model.copyWith(title: v)),
                decoration: InputDecoration(
                  hintText: _model.targets.isEmpty
                      ? 'Rule Name (optional)'
                      : _model.targets.map((t) => t.label).take(2).join(' & '),
                  hintStyle: LockinType.hero(palette)
                      .copyWith(fontSize: 21, color: palette.faint),
                  filled: false,
                  border: InputBorder.none,
                  enabledBorder: InputBorder.none,
                  focusedBorder: InputBorder.none,
                  isDense: true,
                  contentPadding: EdgeInsets.zero,
                ),
              ),
              const SizedBox(height: 6),
              Text(
                _model.plainEnglishSummary,
                style: LockinType.small(
                  palette,
                ).copyWith(fontSize: 13.5, height: 1.4, color: palette.muted),
              ),
              const SizedBox(height: 10),
              Row(
                children: [
                  Expanded(
                    child: Text(
                      widget.metadata.saveDisabled
                          ? 'Save this rule before turning it on.'
                          : _model.enabled
                          ? 'This rule is on.'
                          : 'This rule is off until you turn it on.',
                      style: LockinType.small(palette),
                    ),
                  ),
                  LockinSwitch(
                    value: _model.enabled,
                    onChanged: widget.metadata.saveDisabled
                        ? null
                        : (value) => setState(
                            () => _model = _model.copyWith(enabled: value),
                          ),
                  ),
                ],
              ),
              if (profiles.isNotEmpty) ...[
                const SizedBox(height: 14),
                Wrap(
                  spacing: 8,
                  runSpacing: 8,
                  children: [
                    LockinChip(
                      label: 'Always on',
                      comfortable: true,
                      selected: _model.profileId.isEmpty,
                      onTap: () => setState(
                        () => _model = _model.copyWith(profileId: ''),
                      ),
                    ),
                    for (final entry in profiles.entries)
                      LockinChip(
                        label: entry.value,
                        comfortable: true,
                        selected: _model.profileId == entry.key,
                        onTap: () => setState(
                          () => _model = _model.copyWith(profileId: entry.key),
                        ),
                      ),
                  ],
                ),
              ],
            ],
          ),
        ),
        const SizedBox(height: 16),
        BasicTargetsCard(
          model: _model,
          metadata: widget.metadata,
          onAddTarget: widget.onEditTargets == null
              ? widget.onAddTarget
              : () => _edit(widget.onEditTargets!),
          onRemoveTarget: (id) => setState(() {
            _model = _model.copyWith(
              targets: _model.targets.where((t) => t.id != id).toList(),
            );
          }),
          onToggleSurface: _toggleSurface,
          onInAppBlockingChanged: _setInAppBlocking,
          onSurfacesChanged: _setSurfaces,
          onModelChanged: (next) => setState(() => _model = next),
        ),
        const SizedBox(height: 16),
        BasicConditionsCard(
          model: _model,
          metadata: widget.metadata,
          onModelChanged: (next) => setState(() => _model = next),
          onAddCondition: widget.onEditConditions == null
              ? widget.onAddCondition
              : () => _edit(widget.onEditConditions!),
          onRemoveCondition: (id) => setState(() {
            _model = _model.copyWith(
              companionConditions: _model.companionConditions
                  .where((c) => c.id != id)
                  .toList(),
            );
          }),
        ),
        const SizedBox(height: 16),
        BasicActionCard(
          model: _model,
          metadata: widget.metadata,
          intentionController: _intentionController,
          onModelChanged: (next) => setState(() => _model = next),
          onPickAlarmTone: widget.onPickAlarmTone,
        ),
        if (widget.onDelete != null) ...[
          const SizedBox(height: 16),
          SizedBox(
            width: double.infinity,
            child: LockinButton(
              label: 'Delete Rule',
              kind: LockinButtonKind.danger,
              onPressed: widget.onDelete,
            ),
          ),
        ],
      ],
    );

    if (isWide) {
      body = Align(
        alignment: Alignment.topCenter,
        child: ConstrainedBox(
          constraints: const BoxConstraints(maxWidth: 740),
          child: body,
        ),
      );
    }

    return Material(
      color: palette.background,
      child: Column(
        children: [
          SafeArea(
            bottom: false,
            child: Padding(
              padding: const EdgeInsets.fromLTRB(16, 12, 16, 10),
              child: Row(
                children: [
                  if (widget.onBack != null) ...[
                    IconButton(
                      onPressed: widget.onBack,
                      icon: Icon(Icons.arrow_back_rounded, color: palette.text),
                      constraints: const BoxConstraints.tightFor(
                        width: 40,
                        height: 40,
                      ),
                    ),
                    const SizedBox(width: 4),
                  ],
                  Expanded(
                    child: Text(
                      _model.id.isEmpty ? 'New Rule' : 'Edit Rule',
                      style: LockinType.hero(palette).copyWith(fontSize: 22),
                    ),
                  ),
                  if (widget.onAskAi case final ask?) ...[
                    Tooltip(
                      message: 'Ask AI',
                      child: _RuleHeaderPill(
                        label: 'Ask AI',
                        icon: Icons.auto_awesome_outlined,
                        onTap: () => ask(() => _model),
                      ),
                    ),
                    const SizedBox(width: 8),
                  ],
                  if (widget.onSimulate != null)
                    _RuleHeaderPill(
                      label: 'Simulate',
                      icon: Icons.show_chart_rounded,
                      onTap: () => widget.onSimulate!(_model),
                    ),
                ],
              ),
            ),
          ),
          Expanded(child: body),
          DecoratedBox(
            decoration: BoxDecoration(
              color: palette.background,
              border: Border(top: BorderSide(color: palette.line)),
            ),
            child: SafeArea(
              top: false,
              child: Padding(
                padding: const EdgeInsets.fromLTRB(20, 12, 20, 16),
                child: SizedBox(
                  width: double.infinity,
                  child: LockinButton(
                    label: widget.saveLabel ?? 'Save Rule',
                    onPressed: () => widget.onSave?.call(_model),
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

class _RuleHeaderPill extends StatelessWidget {
  const _RuleHeaderPill({
    required this.label,
    required this.icon,
    required this.onTap,
  });

  final String label;
  final IconData icon;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    return Material(
      color: palette.surface,
      shape: RoundedRectangleBorder(
        borderRadius: BorderRadius.circular(LockinRadius.pill),
        side: BorderSide(color: palette.line),
      ),
      clipBehavior: Clip.antiAlias,
      child: InkWell(
        onTap: onTap,
        child: Padding(
          padding: const EdgeInsets.symmetric(horizontal: 13, vertical: 8),
          child: Row(
            mainAxisSize: MainAxisSize.min,
            children: [
              Icon(icon, size: 16, color: palette.accent),
              const SizedBox(width: 6),
              Text(
                label,
                style: LockinType.small(palette).copyWith(
                  fontSize: 13.5,
                  fontWeight: FontWeight.w600,
                  color: palette.text,
                ),
              ),
            ],
          ),
        ),
      ),
    );
  }
}
