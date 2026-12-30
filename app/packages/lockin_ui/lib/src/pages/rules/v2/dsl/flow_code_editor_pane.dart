import 'package:flutter/material.dart';
import 'package:flutter/services.dart';

import '../../../../colors.dart';
import '../../../../lockin_pill.dart';
import '../../../../type.dart';
import '../models/rule_flow_graph.dart';
import 'flow_dsl_compiler.dart';
import 'flow_dsl_highlighter.dart';
import 'flow_dsl_printer.dart';
import 'flow_dsl_token.dart';

/// Interactive Lock-In Flow DSL (`.lfl`) Code Editor pane with line numbers,
/// live syntax highlighting, instant diagnostics, formatting, and quick snippets.
class FlowCodeEditorPane extends StatefulWidget {
  const FlowCodeEditorPane({
    super.key,
    required this.graph,
    required this.onGraphParsed,
    this.onDiagnosticsChanged,
    this.compact = false,
  });

  final RuleFlowGraph graph;
  final ValueChanged<RuleFlowGraph> onGraphParsed;
  final ValueChanged<List<FlowDslDiagnostic>>? onDiagnosticsChanged;
  final bool compact;

  @override
  State<FlowCodeEditorPane> createState() => _FlowCodeEditorPaneState();
}

class _FlowCodeEditorPaneState extends State<FlowCodeEditorPane> {
  late final FlowDslEditingController _controller;
  final _scrollCtrl = ScrollController();
  final _focusNode = FocusNode();
  List<FlowDslDiagnostic> _diagnostics = const [];
  RuleFlowGraph? _lastEmittedGraph;
  bool _dirtyInvalid = false;

  static const _snippets = <(String, String)>[
    ('Schedule condition', 'schedule(20:00..06:00, days: weekdays)'),
    ('Cooldown condition', 'cooldown(use: 20m, rest: 10m)'),
    (
      'External companion',
      'signal("com.example.habits", "daily_done", op: eq, value: false)',
    ),
    (
      'Extension signal',
      'signal("lockin.builtin.context", "inside_place", key: "home", op: eq, value: true)',
    ),
    (
      'Extra punishment branch',
      '\n  then "Ring Alarm" {\n    alarm sound: "morning_bell", volume: 100%, repeat: 5m for until_cleared\n  }\n',
    ),
  ];

  @override
  void initState() {
    super.initState();
    _controller = FlowDslEditingController(
      text: formatFlowDsl(widget.graph).trimRight(),
    );
    _lastEmittedGraph = widget.graph;
  }

  @override
  void didUpdateWidget(covariant FlowCodeEditorPane oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (!identical(widget.graph, oldWidget.graph) &&
        !identical(widget.graph, _lastEmittedGraph)) {
      final formatted = formatFlowDsl(widget.graph).trimRight();
      if (formatted != _controller.text) {
        _controller.value = TextEditingValue(
          text: formatted,
          selection: TextSelection.collapsed(offset: formatted.length),
        );
      }
      _lastEmittedGraph = widget.graph;
      _diagnostics = const [];
      _controller.diagnostics = const [];
      _dirtyInvalid = false;
    }
  }

  @override
  void dispose() {
    _controller.dispose();
    _scrollCtrl.dispose();
    _focusNode.dispose();
    super.dispose();
  }

  void _onChanged(String source) {
    final result = parseFlowDsl(source, preserveId: widget.graph.id);
    setState(() {
      _diagnostics = result.diagnostics;
      _controller.diagnostics = result.diagnostics;
      _dirtyInvalid = !result.isValid;
    });
    widget.onDiagnosticsChanged?.call(result.diagnostics);
    if (result.isValid && result.graph != null) {
      _lastEmittedGraph = result.graph;
      widget.onGraphParsed(result.graph!);
    }
  }

  void _formatCode() {
    final result = parseFlowDsl(_controller.text, preserveId: widget.graph.id);
    if (!result.isValid || result.graph == null) return;
    final formatted = formatFlowDsl(result.graph!).trimRight();
    _controller.value = TextEditingValue(
      text: formatted,
      selection: TextSelection.collapsed(offset: formatted.length),
    );
    _lastEmittedGraph = result.graph;
    widget.onGraphParsed(result.graph!);
  }

  void _revertCode() {
    final formatted = formatFlowDsl(widget.graph).trimRight();
    _controller.value = TextEditingValue(
      text: formatted,
      selection: TextSelection.collapsed(offset: formatted.length),
    );
    setState(() {
      _diagnostics = const [];
      _controller.diagnostics = const [];
      _dirtyInvalid = false;
    });
    widget.onDiagnosticsChanged?.call(const []);
  }

  void _insertSnippet(String snippet) {
    final sel = _controller.selection;
    final text = _controller.text;
    final start = sel.isValid ? sel.start.clamp(0, text.length) : text.length;
    final end = sel.isValid ? sel.end.clamp(start, text.length) : text.length;
    final next = text.replaceRange(start, end, snippet);
    _controller.value = TextEditingValue(
      text: next,
      selection: TextSelection.collapsed(offset: start + snippet.length),
    );
    _onChanged(next);
    _focusNode.requestFocus();
  }

  void _jumpToDiagnostic(FlowDslDiagnostic d) {
    final offset = d.offset.clamp(0, _controller.text.length);
    _controller.selection = TextSelection.collapsed(offset: offset);
    _focusNode.requestFocus();
  }

  KeyEventResult _handleKey(FocusNode node, KeyEvent event) {
    if (event is KeyDownEvent && event.logicalKey == LogicalKeyboardKey.tab) {
      _insertSnippet('  ');
      return KeyEventResult.handled;
    }
    return KeyEventResult.ignored;
  }

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final errors = _diagnostics.where((d) => !d.isWarning).toList();
    final lineCount = '\n'.allMatches(_controller.text).length + 1;
    final codeStyle = LockinType.body(palette).copyWith(
      fontFamily: 'monospace',
      fontFamilyFallback: const ['Roboto'],
      fontSize: widget.compact ? 12.5 : 13.5,
      height: 1.55,
      color: palette.text,
    );
    final strut = StrutStyle.fromTextStyle(codeStyle, forceStrutHeight: true);

    return ColoredBox(
      color: palette.background,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          _buildToolbar(palette, errors.length),
          Expanded(
            child: LayoutBuilder(
              builder: (context, constraints) {
                final editorMinWidth = (constraints.maxWidth - 72).clamp(
                  260.0,
                  double.infinity,
                );
                return SingleChildScrollView(
                  controller: _scrollCtrl,
                  padding: const EdgeInsets.symmetric(vertical: 14),
                  child: Row(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      // Line number gutter
                      Container(
                        width: 50,
                        padding: const EdgeInsets.only(right: 10, left: 6),
                        decoration: BoxDecoration(
                          border: Border(
                            right: BorderSide(
                              color: palette.line.withValues(alpha: 0.7),
                            ),
                          ),
                        ),
                        child: Column(
                          crossAxisAlignment: CrossAxisAlignment.end,
                          children: [
                            for (var i = 1; i <= lineCount; i++)
                              Text(
                                '$i',
                                maxLines: 1,
                                softWrap: false,
                                strutStyle: strut,
                                style: codeStyle.copyWith(
                                  color: errors.any((e) => e.line == i)
                                      ? palette.danger
                                      : palette.faint,
                                  fontWeight: errors.any((e) => e.line == i)
                                      ? FontWeight.w700
                                      : FontWeight.w400,
                                  fontFeatures: const [
                                    FontFeature.tabularFigures(),
                                  ],
                                ),
                              ),
                          ],
                        ),
                      ),
                      const SizedBox(width: 12),
                      Expanded(
                        child: SingleChildScrollView(
                          scrollDirection: Axis.horizontal,
                          padding: const EdgeInsets.only(right: 16),
                          child: ConstrainedBox(
                            constraints: BoxConstraints(
                              minWidth: editorMinWidth,
                              maxWidth: editorMinWidth > 1200
                                  ? editorMinWidth
                                  : 1200,
                            ),
                            child: Focus(
                              onKeyEvent: _handleKey,
                              child: TextField(
                                key: const Key('flow-code-textfield'),
                                controller: _controller,
                                focusNode: _focusNode,
                                maxLines: null,
                                keyboardType: TextInputType.multiline,
                                autocorrect: false,
                                enableSuggestions: false,
                                style: codeStyle,
                                strutStyle: strut,
                                cursorColor: palette.accent,
                                decoration: const InputDecoration(
                                  isDense: true,
                                  isCollapsed: true,
                                  filled: false,
                                  contentPadding: EdgeInsets.zero,
                                  border: InputBorder.none,
                                  enabledBorder: InputBorder.none,
                                  focusedBorder: InputBorder.none,
                                  disabledBorder: InputBorder.none,
                                ),
                                onChanged: _onChanged,
                              ),
                            ),
                          ),
                        ),
                      ),
                    ],
                  ),
                );
              },
            ),
          ),
          if (errors.isNotEmpty) _buildDiagnosticsBar(palette, errors),
        ],
      ),
    );
  }

  Widget _buildToolbar(LockinPalette palette, int errorCount) {
    return Container(
      padding: const EdgeInsets.symmetric(horizontal: 14, vertical: 8),
      decoration: BoxDecoration(
        color: palette.surface,
        border: Border(bottom: BorderSide(color: palette.line)),
      ),
      child: Wrap(
        spacing: 8,
        runSpacing: 6,
        crossAxisAlignment: WrapCrossAlignment.center,
        alignment: WrapAlignment.spaceBetween,
        children: [
          Row(
            mainAxisSize: MainAxisSize.min,
            children: [
              LockinPill(
                label: errorCount == 0
                    ? 'Flow DSL · Synced'
                    : '$errorCount ${errorCount == 1 ? 'syntax issue' : 'syntax issues'}',
                tone: errorCount == 0 ? LockinTone.ok : LockinTone.danger,
                dot: true,
              ),
            ],
          ),
          Row(
            mainAxisSize: MainAxisSize.min,
            children: [
              PopupMenuButton<String>(
                tooltip: 'Insert snippet',
                color: palette.surfaceHigh,
                onSelected: _insertSnippet,
                itemBuilder: (_) => [
                  for (final s in _snippets)
                    PopupMenuItem<String>(
                      value: s.$2,
                      child: Text(s.$1, style: LockinType.small(palette)),
                    ),
                ],
                child: Padding(
                  padding: const EdgeInsets.symmetric(
                    horizontal: 8,
                    vertical: 4,
                  ),
                  child: Row(
                    mainAxisSize: MainAxisSize.min,
                    children: [
                      Icon(Icons.add_rounded, size: 15, color: palette.accent),
                      const SizedBox(width: 4),
                      Text(
                        'Snippet',
                        style: LockinType.small(palette).copyWith(
                          color: palette.text,
                          fontWeight: FontWeight.w600,
                        ),
                      ),
                    ],
                  ),
                ),
              ),
              _CodeToolButton(
                key: const Key('flow-code-format'),
                icon: Icons.auto_fix_high_rounded,
                label: 'Format',
                onTap: errorCount == 0 ? _formatCode : null,
              ),
              _CodeToolButton(
                key: const Key('flow-code-copy'),
                icon: Icons.copy_rounded,
                label: 'Copy',
                onTap: () =>
                    Clipboard.setData(ClipboardData(text: _controller.text)),
              ),
              if (_dirtyInvalid)
                _CodeToolButton(
                  key: const Key('flow-code-revert'),
                  icon: Icons.undo_rounded,
                  label: 'Revert',
                  onTap: _revertCode,
                ),
            ],
          ),
        ],
      ),
    );
  }

  Widget _buildDiagnosticsBar(
    LockinPalette palette,
    List<FlowDslDiagnostic> errors,
  ) {
    return Container(
      constraints: const BoxConstraints(maxHeight: 132),
      decoration: BoxDecoration(
        color: palette.danger.withValues(alpha: 0.10),
        border: Border(
          top: BorderSide(color: palette.danger.withValues(alpha: 0.45)),
        ),
      ),
      child: ListView.separated(
        shrinkWrap: true,
        padding: const EdgeInsets.symmetric(horizontal: 14, vertical: 8),
        itemCount: errors.length,
        separatorBuilder: (_, _) => const SizedBox(height: 4),
        itemBuilder: (context, index) {
          final d = errors[index];
          return InkWell(
            onTap: () => _jumpToDiagnostic(d),
            borderRadius: BorderRadius.circular(8),
            child: Padding(
              padding: const EdgeInsets.symmetric(horizontal: 4, vertical: 3),
              child: Row(
                children: [
                  Icon(
                    Icons.error_outline_rounded,
                    size: 15,
                    color: palette.danger,
                  ),
                  const SizedBox(width: 8),
                  Expanded(
                    child: Text(
                      'Line ${d.line}:${d.column} — ${d.message}',
                      style: LockinType.small(palette).copyWith(
                        color: palette.danger,
                        fontWeight: FontWeight.w600,
                      ),
                    ),
                  ),
                ],
              ),
            ),
          );
        },
      ),
    );
  }
}

class _CodeToolButton extends StatelessWidget {
  const _CodeToolButton({
    super.key,
    required this.icon,
    required this.label,
    required this.onTap,
  });

  final IconData icon;
  final String label;
  final VoidCallback? onTap;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final enabled = onTap != null;
    return InkWell(
      onTap: onTap,
      borderRadius: BorderRadius.circular(8),
      child: Padding(
        padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 4),
        child: Row(
          mainAxisSize: MainAxisSize.min,
          children: [
            Icon(
              icon,
              size: 15,
              color: enabled ? palette.muted : palette.faint,
            ),
            const SizedBox(width: 4),
            Text(
              label,
              style: LockinType.small(palette).copyWith(
                color: enabled ? palette.text : palette.faint,
                fontWeight: FontWeight.w600,
              ),
            ),
          ],
        ),
      ),
    );
  }
}
