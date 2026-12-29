import 'dart:math' as math;

import 'package:flutter/material.dart';

import '../../../../colors.dart';
import '../models/rule_flow_graph.dart';
import '../models/rule_flow_node.dart';
import 'flow_layout_engine.dart';

/// Paints the subtle dot-grid backdrop, semantic cubic bezier wires, and port rings.
class FlowCanvasPainter extends CustomPainter {
  const FlowCanvasPainter({
    required this.layout,
    required this.palette,
    this.selectedNodeId,
  });

  final FlowLayoutResult layout;
  final LockinPalette palette;
  final String? selectedNodeId;

  @override
  void paint(Canvas canvas, Size size) {
    _paintDotGrid(canvas, size);
    for (final item in layout.edges) {
      final isClear = item.edge.kind == FlowEdgeKind.clear;
      final isHighlighted =
          selectedNodeId != null &&
          (item.edge.fromId == selectedNodeId ||
              item.edge.toId == selectedNodeId);
      final wireColor = isClear
          ? palette.ok
          : _wireColor(item.sourceCategory, item.targetCategory);
      final start = item.start;
      final end = item.end;
      final dy = (end.dy - start.dy) * 0.52;
      final path = Path()
        ..moveTo(start.dx, start.dy)
        ..cubicTo(start.dx, start.dy + dy, end.dx, end.dy - dy, end.dx, end.dy);
      canvas.drawPath(
        isClear ? _dashed(path) : path,
        Paint()
          ..color = wireColor.withValues(
            alpha: isHighlighted ? 0.92 : (isClear ? 0.78 : 0.56),
          )
          ..style = PaintingStyle.stroke
          ..strokeWidth = isHighlighted ? 2.6 : (isClear ? 2.2 : 1.9)
          ..strokeCap = StrokeCap.round,
      );
      _paintAnchor(
        canvas,
        start,
        isClear ? palette.ok : _categoryColor(item.sourceCategory),
      );
      _paintAnchor(
        canvas,
        end,
        isClear ? palette.ok : _categoryColor(item.targetCategory),
      );
    }
  }

  Path _dashed(Path path) {
    final result = Path();
    for (final section in path.computeMetrics()) {
      for (var start = 0.0; start < section.length; start += 12) {
        result.addPath(
          section.extractPath(start, math.min(start + 6, section.length)),
          Offset.zero,
        );
      }
    }
    return result;
  }

  void _paintDotGrid(Canvas canvas, Size size) {
    const step = 18.0;
    const overscan = 720.0;
    final paint = Paint()..color = palette.text.withValues(alpha: 0.065);
    for (var x = -overscan + step / 2; x < size.width + overscan; x += step) {
      for (
        var y = -overscan + step / 2;
        y < size.height + overscan;
        y += step
      ) {
        canvas.drawCircle(Offset(x, y), 1.0, paint);
      }
    }
  }

  void _paintAnchor(Canvas canvas, Offset center, Color ringColor) {
    canvas.drawCircle(center, 4.2, Paint()..color = palette.surface);
    canvas.drawCircle(
      center,
      4.2,
      Paint()
        ..color = ringColor
        ..style = PaintingStyle.stroke
        ..strokeWidth = 1.8,
    );
  }

  Color _categoryColor(FlowNodeCategory category) => switch (category) {
    FlowNodeCategory.detect => palette.info,
    FlowNodeCategory.logic => palette.accent,
    FlowNodeCategory.condition => palette.accent,
    FlowNodeCategory.punish => palette.danger,
  };

  Color _wireColor(FlowNodeCategory from, FlowNodeCategory to) {
    if (to == FlowNodeCategory.punish) return palette.danger;
    if (from == FlowNodeCategory.detect) return palette.info;
    return palette.accent;
  }

  @override
  bool shouldRepaint(FlowCanvasPainter oldDelegate) {
    return oldDelegate.layout != layout ||
        oldDelegate.palette != palette ||
        oldDelegate.selectedNodeId != selectedNodeId;
  }
}
