import 'package:flutter/material.dart';
import 'package:flutter/services.dart';

import '../../../../colors.dart';
import '../../../../lockin_bottom_nav.dart';
import '../../../../type.dart';
import '../../pending_edit_banner.dart';
import '../dsl/flow_code_editor_pane.dart';
import '../dsl/flow_dsl_token.dart';
import '../models/rule_editor_metadata.dart';
import '../models/rule_flow_graph.dart';
import '../models/rule_flow_node.dart';
import '../models/rule_template.dart';
import '../rules_mode_switcher.dart';
import 'add_block_picker_sheet.dart';
import 'block_inspector_sheet.dart';
import 'flow_canvas_controls.dart';
import 'flow_connection_bar.dart';
import 'flow_desktop_editor_layout.dart';
import 'flow_editor_canvas.dart';
import 'flow_settings_sheet.dart';

/// Top-to-bottom pan & zoom Advanced Flow Editor with integrated Lock-In Flow
/// DSL Code Editor across Mobile and Linux Desktop.
class AdvancedFlowEditorScreen extends StatefulWidget {
  const AdvancedFlowEditorScreen({
    super.key,
    required this.initialGraph,
    this.metadata = const RuleEditorMetadata(),
    this.initialSelectedNodeId,
    this.initiallyShowInspector = false,
    this.initialMode = RuleEditorMode.flow,
    this.initiallySplitView = false,
    this.availableBlocks = const [],
    this.installedExtensionIds = const {},
    this.onBack,
    this.onTab,
    this.onSave,
    this.saveLabel,
    this.onSimulate,
    this.onAskAi,
    this.onSwitchToBasic,
    this.onDelete,
    this.pendingSentence,
    this.pendingNotice,
    this.onDiscardPending,
    this.onCompletePending,
  });

  final RuleFlowGraph initialGraph;
  final RuleEditorMetadata metadata;
  final String? initialSelectedNodeId;
  final bool initiallyShowInspector;
  final RuleEditorMode initialMode;
  final bool initiallySplitView;
  final List<FlowBlockOption> availableBlocks;
  final Set<String> installedExtensionIds;
  final VoidCallback? onBack;
  final ValueChanged<LockinTab>? onTab;
  final ValueChanged<RuleFlowGraph>? onSave;

  /// Header and footer button label. Defaults to Save and Save Rule.
  final String? saveLabel;
  final ValueChanged<RuleFlowGraph>? onSimulate;
  final ValueChanged<RuleFlowGraph Function()>? onAskAi;
  final ValueChanged<RuleFlowGraph>? onSwitchToBasic;
  final VoidCallback? onDelete;

  /// Waiting change for this rule. Shown with [onDiscardPending].
  final String? pendingSentence;

  /// Discard refusal shown inside the pending card.
  final String? pendingNotice;
  final VoidCallback? onDiscardPending;
  final VoidCallback? onCompletePending;

  @override
  State<AdvancedFlowEditorScreen> createState() =>
      _AdvancedFlowEditorScreenState();
}

class _AdvancedFlowEditorScreenState extends State<AdvancedFlowEditorScreen> {
  final _canvasController = FlowCanvasController();
  late RuleFlowGraph _graph;
  late RuleEditorMode _mode;
  late bool _splitView;
  String? _selectedNodeId;
  bool _showInspector = false;
  FlowEdgeKind? _connectionKind;
  List<FlowDslDiagnostic> _codeDiagnostics = const [];
  int _nextId = 100;

  @override
  void initState() {
    super.initState();
    _graph = widget.initialGraph;
    _mode = widget.initialMode == RuleEditorMode.code
        ? RuleEditorMode.code
        : RuleEditorMode.flow;
    _splitView = widget.initiallySplitView;
    _selectedNodeId = widget.initialSelectedNodeId;
    _showInspector = widget.initiallyShowInspector;
  }

  @override
  void didUpdateWidget(covariant AdvancedFlowEditorScreen oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (oldWidget.initialMode != widget.initialMode &&
        widget.initialMode != RuleEditorMode.basic) {
      _mode = widget.initialMode;
    }
    if (identical(widget.initialGraph, oldWidget.initialGraph)) return;
    _graph = widget.initialGraph;
    _connectionKind = null;
    if (!_graph.nodes.any((node) => node.id == _selectedNodeId)) {
      _selectedNodeId = null;
      _showInspector = false;
    }
  }

  bool get _hasCodeErrors => _codeDiagnostics.any((d) => !d.isWarning);

  void _cancelConnection() => setState(() => _connectionKind = null);

  void _clearSelection() {
    if (_connectionKind != null) {
      _cancelConnection();
      return;
    }
    if (_selectedNodeId != null || _showInspector) {
      setState(() {
        _selectedNodeId = null;
        _showInspector = false;
      });
    }
  }

  void _onNodeTap(String id) {
    final kind = _connectionKind;
    if (kind == null) {
      setState(() => _selectedNodeId = id);
      return;
    }
    final next = _graph.addEdge(_selectedNodeId!, id, kind: kind);
    if (identical(next, _graph)) return;
    setState(() {
      _graph = next;
      _connectionKind = null;
    });
  }

  void _removeNode(String id) {
    setState(() {
      _graph = _graph.removeNode(id);
      _selectedNodeId = null;
      _showInspector = false;
      _connectionKind = null;
    });
  }

  void _handleBack() {
    if (_connectionKind != null) {
      _cancelConnection();
    } else {
      widget.onBack?.call();
    }
  }

  void _switchToBasic() {
    if (_connectionKind == null &&
        !_hasCodeErrors &&
        _graph.canConvertToBasic()) {
      widget.onSwitchToBasic?.call(_graph);
    }
  }

  void _handleModeChanged(RuleEditorMode next) {
    if (next == RuleEditorMode.basic) {
      _switchToBasic();
      return;
    }
    setState(() {
      _mode = next;
      _connectionKind = null;
      if (next == RuleEditorMode.code) {
        _splitView = false;
      }
    });
  }

  void _handleDeleteShortcut() {
    final id = _selectedNodeId;
    if (id == null || _mode == RuleEditorMode.code) return;
    // Never delete a block while the user is typing inside an inspector text field.
    final focused = FocusManager.instance.primaryFocus;
    if (focused?.context?.widget is EditableText) return;
    _removeNode(id);
  }

  FlowNode _inheritVisionCutoffs(FlowNode node, FlowNode source) =>
      node.copyWith(
        params: {
          ...node.params,
          'falconsLine': source.params['falconsLine'],
          'fiveClassLine': source.params['fiveClassLine'],
        },
      );

  void _updateNode(FlowNode updated) {
    setState(() {
      _graph = _graph.replaceNode(updated);
      if (updated.kind != FlowNodeKind.screenVision) return;
      // The cutoffs apply to the whole rule, not to an individual branch.
      _graph = _graph.copyWith(
        nodes: [
          for (final node in _graph.nodes)
            if (node.kind == FlowNodeKind.screenVision && node.id != updated.id)
              _inheritVisionCutoffs(node, updated)
            else
              node,
        ],
      );
    });
  }

  void _openAddBlock({FlowEdge? onEdge, String? parallelToId}) {
    if (widget.availableBlocks.isEmpty) return;
    final wide = MediaQuery.sizeOf(context).width >= 840;
    showModalBottomSheet<void>(
      context: context,
      isScrollControlled: true,
      useSafeArea: true,
      backgroundColor: Colors.transparent,
      constraints: wide ? const BoxConstraints(maxWidth: 560) : null,
      builder: (sheetCtx) => AddBlockPickerSheet(
        options: widget.availableBlocks,
        installedExtensionIds: widget.installedExtensionIds,
        onSelect: (option) {
          Navigator.pop(sheetCtx);
          String id;
          do {
            id = 'node_${_nextId++}';
          } while (_graph.nodeById(id) != null);
          var created = option.instantiate(id);
          if (created.kind == FlowNodeKind.screenVision) {
            final vision = _graph.nodes
                .where((node) => node.kind == FlowNodeKind.screenVision)
                .firstOrNull;
            if (vision != null) {
              created = _inheritVisionCutoffs(created, vision);
            }
          }
          setState(() {
            if (parallelToId != null) {
              _graph = _graph.addParallelBranch(
                created,
                siblingId: parallelToId,
              );
            } else if (onEdge != null) {
              _graph = _graph.insertNodeOnEdge(onEdge, created);
            } else {
              _graph = _graph.appendNode(created);
            }
            _selectedNodeId = created.id;
            _showInspector = true;
          });
        },
      ),
    );
  }

  void _openFlowSettings() {
    final wide = MediaQuery.sizeOf(context).width >= 840;
    showModalBottomSheet<void>(
      context: context,
      isScrollControlled: true,
      useSafeArea: true,
      backgroundColor: Colors.transparent,
      constraints: wide ? const BoxConstraints(maxWidth: 560) : null,
      builder: (_) => FlowSettingsSheet(
        graph: _graph,
        metadata: widget.metadata,
        onChanged: (next) => setState(() => _graph = next),
        onDelete: widget.onDelete,
      ),
    );
  }

  RuleFlowGraph _validatedGraph() {
    final nextNodes = <FlowNode>[];
    for (final n in _graph.nodes) {
      String warn = '';
      if (n.disabled) {
        nextNodes.add(n.warning.isEmpty ? n : n.copyWith(warning: ''));
        continue;
      }
      if (n.kind == FlowNodeKind.logicNot) {
        final inCount = _graph.edges
            .where((e) => e.toId == n.id && e.kind == FlowEdgeKind.trigger)
            .length;
        if (inCount != 1) {
          warn =
              'NOT requires exactly 1 incoming condition wire (has $inCount).';
        }
      } else if (n.kind == FlowNodeKind.logicAll ||
          n.kind == FlowNodeKind.logicAny) {
        final inCount = _graph.edges
            .where((e) => e.toId == n.id && e.kind == FlowEdgeKind.trigger)
            .length;
        if (inCount == 0) {
          warn = 'Connect at least one condition into this logic gate.';
        }
      } else if (n.kind == FlowNodeKind.extensionSignal &&
          ((n.params['signalId'] as String?) ?? '').isEmpty) {
        warn = 'Pick an extension signal in the inspector.';
      } else if (n.kind == FlowNodeKind.profile &&
          ((n.params['profileId'] as String?) ?? '').isEmpty) {
        warn = 'Choose a profile to match.';
      } else if (n.kind == FlowNodeKind.redirect && n.redirectTarget == null) {
        warn = 'Choose a redirect destination app or surface.';
      }
      nextNodes.add(n.warning == warn ? n : n.copyWith(warning: warn));
    }
    return _graph.copyWith(nodes: nextNodes);
  }

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final displayGraph = _validatedGraph();
    final canSwitchToBasic =
        widget.onSwitchToBasic != null &&
        _connectionKind == null &&
        !_hasCodeErrors &&
        _graph.canConvertToBasic();
    final selectedNode = _selectedNodeId == null
        ? null
        : displayGraph.nodeById(_selectedNodeId!);

    return LayoutBuilder(
      builder: (context, constraints) {
        final isWide = constraints.maxWidth >= 840;
        final connecting = _connectionKind != null;
        final inspecting = !isWide && _showInspector && selectedNode != null;
        final canCanvasShortcuts = _mode == RuleEditorMode.flow || _splitView;

        return PopScope(
          canPop: !connecting && !inspecting,
          onPopInvokedWithResult: (didPop, _) {
            if (didPop) return;
            if (connecting) {
              _cancelConnection();
            } else if (inspecting) {
              setState(() => _showInspector = false);
            }
          },
          child: CallbackShortcuts(
            bindings: {
              if (connecting)
                const SingleActivator(LogicalKeyboardKey.escape):
                    _cancelConnection
              else if (selectedNode != null)
                const SingleActivator(LogicalKeyboardKey.escape):
                    _clearSelection,
              if (isWide && canCanvasShortcuts) ...{
                const SingleActivator(
                  LogicalKeyboardKey.equal,
                  control: true,
                ): () =>
                    _canvasController.zoomBy(0.15),
                const SingleActivator(
                  LogicalKeyboardKey.minus,
                  control: true,
                ): () =>
                    _canvasController.zoomBy(-0.15),
                const SingleActivator(LogicalKeyboardKey.digit0, control: true):
                    _canvasController.fitToView,
                const SingleActivator(LogicalKeyboardKey.delete):
                    _handleDeleteShortcut,
              },
            },
            child: Focus(
              autofocus: true,
              child: isWide
                  ? _buildDesktop(displayGraph, selectedNode, canSwitchToBasic)
                  : _buildMobile(
                      palette,
                      displayGraph,
                      selectedNode,
                      canSwitchToBasic,
                    ),
            ),
          ),
        );
      },
    );
  }

  Widget? _pendingBanner() {
    final discard = widget.onDiscardPending;
    if (discard == null) return null;
    return Padding(
      padding: const EdgeInsets.fromLTRB(16, 8, 16, 8),
      child: PendingEditBanner(
        sentence: widget.pendingSentence ?? '',
        notice: widget.pendingNotice,
        onDiscard: discard,
        onComplete: widget.onCompletePending,
      ),
    );
  }

  Widget _buildCodePane({required bool compact}) {
    return FlowCodeEditorPane(
      graph: _graph,
      compact: compact,
      onGraphParsed: (parsed) {
        setState(() {
          _graph = parsed;
          if (_selectedNodeId != null &&
              !_graph.nodes.any((n) => n.id == _selectedNodeId)) {
            _selectedNodeId = null;
            _showInspector = false;
          }
        });
      },
      onDiagnosticsChanged: (diags) {
        if (!mounted) return;
        setState(() => _codeDiagnostics = diags);
      },
    );
  }

  Widget _buildMobile(
    LockinPalette palette,
    RuleFlowGraph displayGraph,
    FlowNode? selectedNode,
    bool canSwitchToBasic,
  ) {
    final compactActions =
        widget.onAskAi != null &&
        (MediaQuery.sizeOf(context).width < 520 ||
            MediaQuery.textScalerOf(context).scale(13) > 16);
    final pending = _pendingBanner();
    return Material(
      color: palette.background,
      child: Stack(
        children: [
          Column(
            children: [
              SafeArea(
                bottom: false,
                child: Padding(
                  padding: const EdgeInsets.fromLTRB(12, 12, 16, 10),
                  child: Row(
                    children: [
                      if (widget.onBack != null)
                        IconButton(
                          onPressed: _handleBack,
                          icon: Icon(
                            Icons.arrow_back_rounded,
                            color: palette.text,
                          ),
                          constraints: const BoxConstraints.tightFor(
                            width: 40,
                            height: 40,
                          ),
                        ),
                      Expanded(
                        child: GestureDetector(
                          onTap: _openFlowSettings,
                          child: Row(
                            children: [
                              Flexible(
                                child: Text(
                                  displayGraph.title,
                                  maxLines: 1,
                                  overflow: TextOverflow.ellipsis,
                                  style: LockinType.hero(palette)
                                      .copyWith(fontSize: 20),
                                ),
                              ),
                              const SizedBox(width: 4),
                              Icon(
                                Icons.tune_rounded,
                                size: 16,
                                color: palette.muted,
                              ),
                            ],
                          ),
                        ),
                      ),
                      if (widget.onAskAi case final ask?) ...[
                        if (compactActions)
                          IconButton(
                            tooltip: 'Ask AI',
                            color: palette.accent,
                            icon: const Icon(Icons.auto_awesome_outlined),
                            onPressed: () => ask(() => _graph),
                          )
                        else ...[
                          Tooltip(
                            message: 'Ask AI',
                            child: FlowHeaderOutlineButton(
                              icon: Icons.auto_awesome_outlined,
                              label: 'Ask AI',
                              onTap: () => ask(() => _graph),
                            ),
                          ),
                          const SizedBox(width: 8),
                        ],
                      ],
                      if (widget.onSimulate != null) ...[
                        if (compactActions)
                          IconButton(
                            tooltip: 'Simulate',
                            color: palette.accent,
                            icon: const Icon(Icons.show_chart_rounded),
                            onPressed: () => widget.onSimulate!(_graph),
                          )
                        else
                          Tooltip(
                            message: 'Simulate',
                            child: FlowHeaderOutlineButton(
                              icon: Icons.show_chart_rounded,
                              label: 'Simulate',
                              onTap: () => widget.onSimulate!(_graph),
                            ),
                          ),
                        const SizedBox(width: 8),
                      ],
                      FlowHeaderAccentButton(
                        label: widget.saveLabel ?? 'Save',
                        onTap: () {
                          if (!_hasCodeErrors) widget.onSave?.call(_graph);
                        },
                      ),
                    ],
                  ),
                ),
              ),
              Padding(
                padding: const EdgeInsets.fromLTRB(16, 0, 16, 8),
                child: Align(
                  alignment: Alignment.centerLeft,
                  child: RulesModeSwitcher(
                    compact: true,
                    isAdvanced: true,
                    mode: _mode,
                    onModeChanged: _handleModeChanged,
                    basicEnabled: canSwitchToBasic,
                    onChanged: (advanced) {
                      if (!advanced) _switchToBasic();
                    },
                  ),
                ),
              ),
              ?pending,
              if (canSwitchToBasic && _mode == RuleEditorMode.flow)
                Padding(
                  padding: const EdgeInsets.fromLTRB(18, 0, 18, 8),
                  child: FlowSimplifyBanner(onConvert: _switchToBasic),
                ),
              Expanded(
                child: _mode == RuleEditorMode.code
                    ? _buildCodePane(compact: true)
                    : _buildCanvas(
                        displayGraph,
                        compact: true,
                        selectedNode: selectedNode,
                      ),
              ),
            ],
          ),
          if (_mode == RuleEditorMode.flow &&
              selectedNode != null &&
              _showInspector &&
              _connectionKind == null)
            Positioned.fill(
              child: BlockInspectorSheet(
                node: selectedNode,
                metadata: widget.metadata,
                graph: displayGraph,
                onRemoveEdge: (edge) =>
                    setState(() => _graph = _graph.removeEdge(edge)),
                onAddParallel: widget.availableBlocks.isEmpty
                    ? null
                    : () => _openAddBlock(parallelToId: selectedNode.id),
                onChanged: _updateNode,
                onDelete: () => _removeNode(selectedNode.id),
                onClose: () => setState(() => _showInspector = false),
              ),
            ),
        ],
      ),
    );
  }

  Widget _buildDesktop(
    RuleFlowGraph displayGraph,
    FlowNode? selectedNode,
    bool canSwitchToBasic,
  ) {
    return FlowDesktopEditorLayout(
      canvas: _buildCanvas(
        displayGraph,
        compact: false,
        selectedNode: selectedNode,
      ),
      codeEditor: _buildCodePane(compact: false),
      graph: displayGraph,
      selectedNode: selectedNode,
      metadata: widget.metadata,
      connecting: _connectionKind != null,
      mode: _mode,
      onModeChanged: _handleModeChanged,
      splitView: _splitView,
      onToggleSplit: () => setState(() {
        _splitView = !_splitView;
        if (_splitView && _mode == RuleEditorMode.code) {
          _mode = RuleEditorMode.flow;
        }
      }),
      onBack: widget.onBack == null ? null : _handleBack,
      onTab: widget.onTab,
      onSettings: _openFlowSettings,
      onSimulate: widget.onSimulate == null
          ? null
          : () => widget.onSimulate!(_graph),
      onAskAi: widget.onAskAi == null
          ? null
          : () => widget.onAskAi!(() => _graph),
      onSave: () {
        if (!_hasCodeErrors) widget.onSave?.call(_graph);
      },
      saveLabel: widget.saveLabel ?? 'Save Rule',
      onSwitchToBasic: canSwitchToBasic ? _switchToBasic : null,
      onNodeChanged: _updateNode,
      onRemoveEdge: (edge) => setState(() => _graph = _graph.removeEdge(edge)),
      onAddParallel: selectedNode == null || widget.availableBlocks.isEmpty
          ? null
          : () => _openAddBlock(parallelToId: selectedNode.id),
      onRemoveNode: selectedNode == null
          ? null
          : () => _removeNode(selectedNode.id),
      onCloseInspector: _clearSelection,
      banner: _pendingBanner(),
    );
  }

  Widget _buildCanvas(
    RuleFlowGraph displayGraph, {
    required bool compact,
    required FlowNode? selectedNode,
  }) {
    final kind = _connectionKind;
    final adding = kind == null && widget.availableBlocks.isNotEmpty;
    final available = <FlowEdgeKind, Set<String>>{
      if (selectedNode != null)
        for (final kind in FlowEdgeKind.values)
          kind: {
            for (final target in displayGraph.nodes)
              if (_graph.canAddEdge(selectedNode.id, target.id, kind: kind))
                target.id,
          },
    };
    final kinds = [
      for (final entry in available.entries)
        if (entry.value.isNotEmpty) entry.key,
    ];
    final showSelectionBar =
        selectedNode != null &&
        !(compact && _showInspector) &&
        (compact || kind != null || kinds.isNotEmpty);

    return FlowEditorCanvas(
      graph: displayGraph,
      compact: compact,
      selectedId: selectedNode?.id,
      controller: _canvasController,
      onNodeTap: _onNodeTap,
      onClearSelection: kind == null ? _clearSelection : null,
      onInsertBlock: adding ? (edge) => _openAddBlock(onEdge: edge) : null,
      onAddBlock: adding ? _openAddBlock : null,
      destinations: kind == null ? null : available[kind] ?? const <String>{},
      selectionBar: !showSelectionBar
          ? null
          : FlowConnectionBar(
              source: selectedNode,
              availableKinds: kinds,
              kind: kind,
              onEdit: compact
                  ? () => setState(() => _showInspector = true)
                  : null,
              onConnect: () => setState(() {
                _showInspector = false;
                _connectionKind = kinds.first;
              }),
              onKindChanged: (next) => setState(() => _connectionKind = next),
              onCancel: _cancelConnection,
            ),
    );
  }
}
