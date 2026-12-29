import 'dart:math' as math;

import 'package:flutter/gestures.dart';
import 'package:flutter/material.dart';
import 'package:flutter/services.dart';

import '../../../../colors.dart';
import '../models/rule_flow_graph.dart';
import 'flow_canvas_controls.dart';
import 'flow_canvas_painter.dart';
import 'flow_layout_engine.dart';
import 'flow_node_card.dart';

/// Controller allowing the host editor to trigger fit/zoom actions via keyboard shortcuts.
class FlowCanvasController {
  VoidCallback? _fit;
  void Function(double delta)? _zoom;

  void fitToView() => _fit?.call();
  void zoomBy(double delta) => _zoom?.call(delta);
}

/// Pan/zoom viewport and screen-space controls shared by both editor layouts.
class FlowEditorCanvas extends StatefulWidget {
  const FlowEditorCanvas({
    super.key,
    required this.graph,
    required this.compact,
    required this.selectedId,
    required this.onNodeTap,
    required this.onInsertBlock,
    required this.onAddBlock,
    this.onClearSelection,
    this.controller,
    this.destinations,
    this.selectionBar,
  });

  final RuleFlowGraph graph;
  final bool compact;
  final String? selectedId;
  final ValueChanged<String> onNodeTap;
  final ValueChanged<FlowEdge>? onInsertBlock;
  final VoidCallback? onAddBlock;
  final VoidCallback? onClearSelection;
  final FlowCanvasController? controller;
  final Set<String>? destinations;
  final Widget? selectionBar;

  @override
  State<FlowEditorCanvas> createState() => _FlowEditorCanvasState();
}

class _FlowEditorCanvasState extends State<FlowEditorCanvas> {
  final _transform = TransformationController();
  Size? _lastViewport;
  FlowLayoutResult? _lastLayout;
  bool _userMoved = false;
  bool _initialized = false;

  @override
  void initState() {
    super.initState();
    _attachController();
  }

  @override
  void didUpdateWidget(covariant FlowEditorCanvas oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (oldWidget.controller != widget.controller) {
      oldWidget.controller?._fit = null;
      oldWidget.controller?._zoom = null;
      _attachController();
    }
    // Re-center/fit if topology size changed significantly and user hasn't manually panned.
    if (oldWidget.graph.nodes.length != widget.graph.nodes.length &&
        !_userMoved) {
      _initialized = false;
    }
  }

  void _attachController() {
    widget.controller?._fit = _fitCurrent;
    widget.controller?._zoom = (delta) {
      final vp = _lastViewport;
      if (vp != null) _zoomAt(vp.center(Offset.zero), delta);
    };
  }

  @override
  void dispose() {
    widget.controller?._fit = null;
    widget.controller?._zoom = null;
    _transform.dispose();
    super.dispose();
  }

  Matrix4 _computeFitMatrix(
    Size viewport,
    FlowLayoutResult layout, {
    bool forceOneToOne = false,
  }) {
    final bounds = layout.contentBounds;
    if (bounds.isEmpty || viewport.width <= 0 || viewport.height <= 0) {
      return Matrix4.identity();
    }
    const padX = 28.0;
    const padTop = 24.0;
    const padBottom = 96.0;
    final availW = math.max(120.0, viewport.width - padX * 2);
    final availH = math.max(160.0, viewport.height - padTop - padBottom);
    final scale = forceOneToOne
        ? 1.0
        : math
              .min(availW / bounds.width, availH / bounds.height)
              .clamp(0.45, 1.0);
    final tx =
        (viewport.width - bounds.width * scale) / 2 - bounds.left * scale;
    final scaledH = bounds.height * scale;
    final ty = scaledH < availH
        ? padTop + (availH - scaledH) * 0.25 - bounds.top * scale
        : padTop - bounds.top * scale;
    return Matrix4.diagonal3Values(scale, scale, scale)
      ..setTranslationRaw(tx, ty, 0);
  }

  void _fitCurrent({bool oneToOne = false}) {
    final vp = _lastViewport;
    final layout = _lastLayout;
    if (vp == null || layout == null) return;
    _userMoved = false;
    _transform.value = _computeFitMatrix(vp, layout, forceOneToOne: oneToOne);
  }

  void _zoomAt(Offset center, double delta) {
    final current = _transform.value.getMaxScaleOnAxis();
    final scale = (current + delta).clamp(0.35, 2.0);
    if ((scale - current).abs() < 0.0001) return;
    _userMoved = true;
    final scenePoint = _transform.toScene(center);
    _transform.value = Matrix4.diagonal3Values(scale, scale, scale)
      ..setTranslationRaw(
        center.dx - scenePoint.dx * scale,
        center.dy - scenePoint.dy * scale,
        0,
      );
  }

  void _handlePointerSignal(PointerSignalEvent event) {
    if (event is! PointerScrollEvent) return;
    final keys = HardwareKeyboard.instance.logicalKeysPressed;
    final ctrlOrMeta =
        keys.contains(LogicalKeyboardKey.controlLeft) ||
        keys.contains(LogicalKeyboardKey.controlRight) ||
        keys.contains(LogicalKeyboardKey.metaLeft) ||
        keys.contains(LogicalKeyboardKey.metaRight);
    if (ctrlOrMeta) {
      final delta = -event.scrollDelta.dy * 0.0018;
      _zoomAt(event.localPosition, delta);
    } else {
      // Smoothly pan the canvas on scroll wheel / two-finger trackpad scroll.
      _userMoved = true;
      final m = _transform.value.clone();
      final nextTx = m.storage[12] - event.scrollDelta.dx;
      final nextTy = m.storage[13] - event.scrollDelta.dy;
      m.setTranslationRaw(nextTx, nextTy, 0);
      _transform.value = m;
    }
  }

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final destinations = widget.destinations;
    return LayoutBuilder(
      builder: (context, constraints) {
        final viewport = constraints.biggest;
        final layout = FlowLayoutEngine.compute(
          widget.graph,
          viewportWidth: viewport.width,
          compact: widget.compact,
        );
        final viewportChanged =
            _lastViewport == null ||
            (_lastViewport!.width - viewport.width).abs() > 24 ||
            (_lastViewport!.height - viewport.height).abs() > 24;
        _lastViewport = viewport;
        _lastLayout = layout;

        // Auto-center and fit on first render or window resize when untouched.
        if ((!_initialized || (viewportChanged && !_userMoved)) &&
            !layout.contentBounds.isEmpty) {
          _initialized = true;
          _transform.value = _computeFitMatrix(viewport, layout);
        }

        final center = viewport.center(Offset.zero);
        return Stack(
          children: [
            Positioned.fill(
              child: Listener(
                onPointerSignal: _handlePointerSignal,
                child: InteractiveViewer(
                  transformationController: _transform,
                  constrained: false,
                  boundaryMargin: const EdgeInsets.all(420),
                  minScale: 0.35,
                  maxScale: 2.0,
                  onInteractionStart: (_) => _userMoved = true,
                  child: SizedBox(
                    width: layout.canvasSize.width,
                    height: layout.canvasSize.height,
                    child: Stack(
                      clipBehavior: Clip.none,
                      children: [
                        Positioned.fill(
                          child: GestureDetector(
                            behavior: HitTestBehavior.opaque,
                            onTap: destinations == null
                                ? widget.onClearSelection
                                : null,
                            child: CustomPaint(
                              painter: FlowCanvasPainter(
                                layout: layout,
                                palette: palette,
                                selectedNodeId: widget.selectedId,
                              ),
                            ),
                          ),
                        ),
                        if (widget.onInsertBlock case final insert?)
                          for (final port in layout.insertPorts)
                            Positioned(
                              left: port.center.dx - 13,
                              top: port.center.dy - 13,
                              width: 26,
                              height: 26,
                              child: Tooltip(
                                message: 'Insert block here',
                                child: Material(
                                  color: palette.surface,
                                  shape: CircleBorder(
                                    side: BorderSide(
                                      color: palette.line,
                                      width: 1.3,
                                    ),
                                  ),
                                  clipBehavior: Clip.antiAlias,
                                  child: InkWell(
                                    key: ValueKey(('insert', port.edge)),
                                    hoverColor: palette.accent.withValues(
                                      alpha: 0.16,
                                    ),
                                    onTap: () => insert(port.edge),
                                    child: Icon(
                                      Icons.add_rounded,
                                      size: 15,
                                      color: palette.muted,
                                      semanticLabel: 'Insert block',
                                    ),
                                  ),
                                ),
                              ),
                            ),
                        for (final node in widget.graph.nodes)
                          if (layout.nodeRects[node.id] case final rect?)
                            Positioned.fromRect(
                              rect: rect,
                              child: FlowNodeCard(
                                key: Key('flow-node-${node.id}'),
                                node: node,
                                selected: widget.selectedId == node.id,
                                isDestination:
                                    destinations?.contains(node.id) ?? false,
                                dimmed:
                                    destinations != null &&
                                    widget.selectedId != node.id &&
                                    !destinations.contains(node.id),
                                onTap:
                                    destinations == null ||
                                        destinations.contains(node.id)
                                    ? () => widget.onNodeTap(node.id)
                                    : null,
                              ),
                            ),
                      ],
                    ),
                  ),
                ),
              ),
            ),
            Positioned(
              left: 18,
              right: 18,
              bottom: 20,
              child: Column(
                mainAxisSize: MainAxisSize.min,
                children: [
                  if (widget.selectionBar case final bar?) ...[
                    bar,
                    const SizedBox(height: 8),
                  ],
                  ValueListenableBuilder<Matrix4>(
                    valueListenable: _transform,
                    builder: (context, value, _) => FlowFloatingToolbar(
                      zoom: value.getMaxScaleOnAxis(),
                      onResetZoom: () => _fitCurrent(),
                      onResetOneToOne: () => _fitCurrent(oneToOne: true),
                      onZoomOut: () => _zoomAt(center, -0.15),
                      onZoomIn: () => _zoomAt(center, 0.15),
                      onAddBlock: widget.onAddBlock,
                    ),
                  ),
                ],
              ),
            ),
          ],
        );
      },
    );
  }
}
