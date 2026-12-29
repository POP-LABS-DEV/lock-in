import 'package:flutter/material.dart';

import '../../../../colors.dart';
import '../../../../lockin_bottom_nav.dart';
import '../../../../lockin_pill.dart';
import '../../../../type.dart';
import '../models/rule_editor_metadata.dart';
import '../models/rule_flow_graph.dart';
import '../models/rule_flow_node.dart';
import '../rules_mode_switcher.dart';
import 'block_inspector_content.dart';
import 'flow_canvas_controls.dart';

/// Wide desktop editor chrome with a full-width header, auto-hiding responsive
/// inspector (docked on >=1180px, slide-over on 840–1179px), and Flow / Code /
/// Split workspace support.
class FlowDesktopEditorLayout extends StatelessWidget {
  const FlowDesktopEditorLayout({
    super.key,
    required this.canvas,
    this.codeEditor,
    required this.graph,
    required this.selectedNode,
    required this.metadata,
    required this.connecting,
    this.mode = RuleEditorMode.flow,
    this.onModeChanged,
    this.splitView = false,
    this.onToggleSplit,
    this.onBack,
    this.onTab,
    required this.onSettings,
    this.onSimulate,
    this.onAskAi,
    required this.onSave,
    required this.saveLabel,
    this.onSwitchToBasic,
    required this.onNodeChanged,
    required this.onRemoveEdge,
    this.onAddParallel,
    this.onRemoveNode,
    this.onCloseInspector,
    this.banner,
  });

  final Widget canvas;
  final Widget? codeEditor;
  final RuleFlowGraph graph;
  final FlowNode? selectedNode;
  final RuleEditorMetadata metadata;
  final bool connecting;
  final RuleEditorMode mode;
  final ValueChanged<RuleEditorMode>? onModeChanged;
  final bool splitView;
  final VoidCallback? onToggleSplit;
  final VoidCallback? onBack;
  final ValueChanged<LockinTab>? onTab;
  final VoidCallback onSettings;
  final VoidCallback? onSimulate;
  final VoidCallback? onAskAi;
  final VoidCallback onSave;
  final String saveLabel;
  final VoidCallback? onSwitchToBasic;
  final ValueChanged<FlowNode> onNodeChanged;
  final ValueChanged<FlowEdge> onRemoveEdge;
  final VoidCallback? onAddParallel;
  final VoidCallback? onRemoveNode;
  final VoidCallback? onCloseInspector;

  /// Shown under the header inside the workspace column (never over the rail).
  final Widget? banner;

  static const _inspectorWidth = 360.0;
  static const _dockWorkspaceMinWidth = 1100.0;
  static const _splitWorkspaceMinWidth = 1020.0;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    return Material(
      color: palette.background,
      child: Row(
        children: [
          _navigationRail(palette),
          Expanded(
            child: LayoutBuilder(
              builder: (context, constraints) {
                final workspaceWidth = constraints.maxWidth;
                final canSplit =
                    codeEditor != null &&
                    onToggleSplit != null &&
                    workspaceWidth >= _splitWorkspaceMinWidth;
                final activeSplit = canSplit && splitView;
                final showInspector =
                    selectedNode != null &&
                    (mode == RuleEditorMode.flow || activeSplit);
                final dockInspector =
                    showInspector &&
                    !activeSplit &&
                    workspaceWidth >= _dockWorkspaceMinWidth;
                final slideOverInspector = showInspector && !dockInspector;

                return Column(
                  children: [
                    _header(
                      palette,
                      workspaceWidth: workspaceWidth,
                      canSplit: canSplit,
                      activeSplit: activeSplit,
                    ),
                    ?banner,
                    Expanded(
                      child: Stack(
                        children: [
                          Positioned.fill(
                            child: Row(
                              children: [
                                Expanded(
                                  child: _workspaceBody(
                                    palette,
                                    activeSplit: activeSplit,
                                  ),
                                ),
                                if (dockInspector)
                                  _inspectorPanel(palette, elevated: false),
                              ],
                            ),
                          ),
                          if (slideOverInspector)
                            Positioned(
                              top: 0,
                              bottom: 0,
                              right: 0,
                              width: _inspectorWidth.clamp(
                                280.0,
                                workspaceWidth * 0.85,
                              ),
                              child: _inspectorPanel(palette, elevated: true),
                            ),
                        ],
                      ),
                    ),
                  ],
                );
              },
            ),
          ),
        ],
      ),
    );
  }

  Widget _workspaceBody(LockinPalette palette, {required bool activeSplit}) {
    if (activeSplit && codeEditor != null) {
      return Row(
        children: [
          Expanded(flex: 11, child: canvas),
          VerticalDivider(width: 1, thickness: 1, color: palette.line),
          Expanded(flex: 9, child: codeEditor!),
        ],
      );
    }
    if (mode == RuleEditorMode.code && codeEditor != null) {
      return codeEditor!;
    }
    return canvas;
  }

  Widget _navigationRail(LockinPalette palette) {
    return DecoratedBox(
      decoration: BoxDecoration(
        color: palette.surface,
        border: Border(right: BorderSide(color: palette.line)),
      ),
      child: NavigationRail(
        backgroundColor: palette.surface,
        selectedIndex: 0,
        onDestinationSelected: onTab == null
            ? null
            : (i) => onTab!(LockinTab.values[i]),
        labelType: NavigationRailLabelType.all,
        indicatorColor: palette.accent.withValues(alpha: 0.16),
        selectedIconTheme: IconThemeData(color: palette.accent),
        unselectedIconTheme: IconThemeData(color: palette.faint),
        selectedLabelTextStyle: LockinType.small(palette).copyWith(
          color: palette.text,
          fontWeight: FontWeight.w600,
          fontSize: 12,
          fontFamily: 'Roboto',
        ),
        unselectedLabelTextStyle: LockinType.small(palette)
            .copyWith(color: palette.faint, fontSize: 12, fontFamily: 'Roboto'),
        destinations: [
          for (final tab in LockinTab.values)
            NavigationRailDestination(
              icon: Icon(tab.icon),
              selectedIcon: Icon(tab.selectedIcon),
              label: Text(tab.label),
            ),
        ],
      ),
    );
  }

  Widget _header(
    LockinPalette palette, {
    required double workspaceWidth,
    required bool canSplit,
    required bool activeSplit,
  }) {
    final compactActions = workspaceWidth < 860;
    final singleRow = workspaceWidth >= 980;
    final switcher = RulesModeSwitcher(
      compact: true,
      isAdvanced: true,
      mode: onModeChanged != null ? mode : null,
      onModeChanged: onModeChanged,
      basicEnabled: onSwitchToBasic != null,
      onChanged: (advanced) {
        if (!advanced) onSwitchToBasic?.call();
      },
    );

    final splitButton = canSplit
        ? Tooltip(
            message: activeSplit
                ? 'Exit split Flow + Code view'
                : 'Split Flow + Code side by side',
            child: Material(
              color: activeSplit
                  ? palette.accent.withValues(alpha: 0.16)
                  : palette.surface,
              shape: RoundedRectangleBorder(
                borderRadius: BorderRadius.circular(LockinRadius.pill),
                side: BorderSide(
                  color: activeSplit ? palette.accent : palette.line,
                ),
              ),
              clipBehavior: Clip.antiAlias,
              child: InkWell(
                key: const Key('v2-mode-split'),
                onTap: onToggleSplit,
                child: Padding(
                  padding: const EdgeInsets.symmetric(
                    horizontal: 10,
                    vertical: 6,
                  ),
                  child: Row(
                    mainAxisSize: MainAxisSize.min,
                    children: [
                      Icon(
                        Icons.vertical_split_rounded,
                        size: 15,
                        color: activeSplit ? palette.accent : palette.muted,
                      ),
                      const SizedBox(width: 5),
                      Text(
                        'Split',
                        style: LockinType.small(palette).copyWith(
                          fontSize: 12.5,
                          fontWeight: FontWeight.w600,
                          color: activeSplit ? palette.accent : palette.text,
                        ),
                      ),
                    ],
                  ),
                ),
              ),
            ),
          )
        : null;

    return Container(
      padding: const EdgeInsets.symmetric(horizontal: 20),
      decoration: BoxDecoration(
        color: palette.background,
        border: Border(bottom: BorderSide(color: palette.line)),
      ),
      child: Column(
        children: [
          SizedBox(
            height: 56,
            child: Row(
              children: [
                if (onBack != null) ...[
                  IconButton(
                    tooltip: 'Back',
                    onPressed: onBack,
                    icon: Icon(Icons.arrow_back_rounded, color: palette.muted),
                  ),
                  const SizedBox(width: 4),
                ],
                Expanded(
                  child: Align(
                    alignment: Alignment.centerLeft,
                    child: Tooltip(
                      message: 'Flow Settings',
                      child: InkWell(
                        onTap: onSettings,
                        borderRadius: BorderRadius.circular(10),
                        child: Padding(
                          padding: const EdgeInsets.symmetric(
                            horizontal: 6,
                            vertical: 6,
                          ),
                          child: Row(
                            mainAxisSize: MainAxisSize.min,
                            children: [
                              Flexible(
                                child: Text(
                                  graph.title,
                                  maxLines: 1,
                                  overflow: TextOverflow.ellipsis,
                                  style: LockinType.hero(palette)
                                      .copyWith(fontSize: 20),
                                ),
                              ),
                              const SizedBox(width: 6),
                              Icon(
                                Icons.tune_rounded,
                                size: 17,
                                color: palette.muted,
                              ),
                            ],
                          ),
                        ),
                      ),
                    ),
                  ),
                ),
                if (singleRow) ...[
                  const SizedBox(width: 12),
                  switcher,
                  if (splitButton != null) ...[
                    const SizedBox(width: 8),
                    splitButton,
                  ],
                ],
                if (onAskAi case final ask?) ...[
                  const SizedBox(width: 10),
                  Tooltip(
                    message: 'Ask AI',
                    child: FlowHeaderOutlineButton(
                      icon: Icons.auto_awesome_outlined,
                      label: 'Ask AI',
                      onTap: ask,
                    ),
                  ),
                ],
                if (onSimulate case final simulate?) ...[
                  const SizedBox(width: 8),
                  if (compactActions)
                    IconButton(
                      tooltip: 'Simulate',
                      onPressed: simulate,
                      icon: Icon(
                        Icons.show_chart_rounded,
                        color: palette.accent,
                      ),
                    )
                  else
                    FlowHeaderOutlineButton(
                      icon: Icons.show_chart_rounded,
                      label: 'Simulate',
                      onTap: simulate,
                    ),
                ],
                const SizedBox(width: 10),
                FlowHeaderAccentButton(label: saveLabel, onTap: onSave),
              ],
            ),
          ),
          if (!singleRow)
            Padding(
              padding: const EdgeInsets.only(bottom: 10),
              child: Row(
                children: [
                  switcher,
                  if (splitButton != null) ...[
                    const SizedBox(width: 8),
                    splitButton,
                  ],
                ],
              ),
            ),
        ],
      ),
    );
  }

  Widget _inspectorPanel(LockinPalette palette, {required bool elevated}) {
    final node = selectedNode!;
    final content = Container(
      width: _inspectorWidth,
      decoration: BoxDecoration(
        color: palette.surface,
        border: Border(left: BorderSide(color: palette.line)),
        boxShadow: elevated
            ? [
                BoxShadow(
                  color: Colors.black.withValues(alpha: 0.36),
                  blurRadius: 24,
                  offset: const Offset(-6, 0),
                ),
              ]
            : null,
      ),
      child: ExcludeFocus(
        excluding: connecting,
        child: IgnorePointer(
          ignoring: connecting,
          child: Opacity(
            opacity: connecting ? 0.56 : 1,
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                Padding(
                  padding: const EdgeInsets.fromLTRB(20, 16, 10, 10),
                  child: Row(
                    children: [
                      LockinPill(
                        label: switch (node.category) {
                          FlowNodeCategory.detect => 'Detection Block',
                          FlowNodeCategory.logic => 'Logic Block',
                          FlowNodeCategory.condition => 'Condition Block',
                          FlowNodeCategory.punish => 'Punishment Block',
                        },
                        tone: node.tone,
                        dot: true,
                      ),
                      const Spacer(),
                      IconButton(
                        tooltip: 'Delete block',
                        onPressed: onRemoveNode,
                        icon: Icon(
                          Icons.delete_outline_rounded,
                          color: palette.muted,
                          size: 20,
                        ),
                      ),
                      if (onCloseInspector != null)
                        IconButton(
                          key: const Key('desktop-inspector-close'),
                          tooltip: 'Close inspector',
                          onPressed: onCloseInspector,
                          icon: Icon(
                            Icons.close_rounded,
                            color: palette.muted,
                            size: 20,
                          ),
                        ),
                    ],
                  ),
                ),
                Divider(height: 1, color: palette.line),
                Expanded(
                  child: SingleChildScrollView(
                    key: ValueKey(node.id),
                    padding: const EdgeInsets.fromLTRB(20, 16, 20, 24),
                    child: BlockInspectorContent(
                      node: node,
                      metadata: metadata,
                      graph: graph,
                      onRemoveEdge: onRemoveEdge,
                      onAddParallel: onAddParallel,
                      onChanged: onNodeChanged,
                    ),
                  ),
                ),
              ],
            ),
          ),
        ),
      ),
    );
    return elevated
        ? Material(color: Colors.transparent, child: content)
        : content;
  }
}
