import 'package:flutter/material.dart';

import '../../../colors.dart';
import '../../../lockin_button.dart';
import '../../../type.dart';
import '../rule_draft.dart';

/// Semantic icon and accent color for a stored gate line.
(IconData, Color) flowNodeVisual(
  LockinPalette p,
  String title, {
  bool quotaLimit = false,
}) {
  if (quotaLimit) return (Icons.hourglass_bottom_rounded, p.accent);
  final t = title.toLowerCase();
  if (t.contains('schedule') || t.contains('window')) {
    return (Icons.schedule_rounded, p.info);
  }
  if (t.contains('after use') || t.contains('cooldown')) {
    return (Icons.timer_outlined, p.accent);
  }
  if (t.contains('signal') || t.contains('fact')) {
    return (Icons.sensors_outlined, p.ok);
  }
  if (t == 'not') return (Icons.do_not_disturb_on_outlined, p.danger);
  if (t == 'all' || t == 'any') return (Icons.account_tree_outlined, p.accent);
  if (t.contains('profile')) return (Icons.layers_outlined, p.info);
  return (Icons.all_inclusive_rounded, p.muted);
}

/// Semantic icon and accent color for an added gate block kind.
(IconData, Color) flowKindVisual(LockinPalette p, GateAddKind kind) =>
    switch (kind) {
      GateAddKind.schedule => (Icons.schedule_rounded, p.info),
      GateAddKind.quota => (Icons.hourglass_bottom_rounded, p.accent),
      GateAddKind.cooldown => (Icons.timer_outlined, p.accent),
      GateAddKind.signal => (Icons.sensors_outlined, p.ok),
      GateAddKind.always => (Icons.all_inclusive_rounded, p.muted),
      GateAddKind.all => (Icons.join_inner_outlined, p.accent),
      GateAddKind.any => (Icons.join_full_outlined, p.info),
    };

/// Color-coded rounded square badge for a block flow node.
class FlowNodeBadge extends StatelessWidget {
  const FlowNodeBadge({
    super.key,
    required this.icon,
    required this.color,
    this.size = 26,
  });

  final IconData icon;
  final Color color;
  final double size;

  @override
  Widget build(BuildContext context) {
    final p = LockinPalette.of(context);
    return Container(
      width: size,
      height: size,
      decoration: BoxDecoration(
        color: p.tint(color, 0.16),
        borderRadius: BorderRadius.circular(7),
        border: Border.all(color: color.withValues(alpha: 0.32)),
      ),
      alignment: Alignment.center,
      child: Icon(icon, size: size * 0.58, color: color),
    );
  }
}

/// Recessed accent-tinted frame hosting the visual node-and-wire canvas.
class FlowCanvasFrame extends StatelessWidget {
  const FlowCanvasFrame({super.key, required this.child});

  final Widget child;

  @override
  Widget build(BuildContext context) {
    final p = LockinPalette.of(context);
    return Container(
      padding: const EdgeInsets.all(11),
      decoration: BoxDecoration(
        color: Color.alphaBlend(p.accent.withValues(alpha: 0.04), p.background),
        borderRadius: BorderRadius.circular(14),
        border: Border.all(color: p.accent.withValues(alpha: 0.30)),
      ),
      child: child,
    );
  }
}

/// Colored logic pill header (`ALL`, `ANY`, `NOT`, `GATE`) + readable subtitle.
class FlowLogicHeader extends StatelessWidget {
  const FlowLogicHeader({
    super.key,
    required this.group,
    required this.writable,
    required this.onOpenAdd,
  });

  final String group;
  final bool writable;
  final VoidCallback onOpenAdd;

  @override
  Widget build(BuildContext context) {
    final p = LockinPalette.of(context);
    final upper = group.toUpperCase();
    final (icon, color, sub) = switch (upper) {
      'ANY' => (Icons.join_full_outlined, p.info, 'Any block triggers'),
      'NOT' => (Icons.do_not_disturb_on_outlined, p.danger, 'Inverted match'),
      'ALL' => (Icons.join_inner_outlined, p.accent, 'All blocks must match'),
      _ when upper.contains('AFTER USE') => (
        Icons.timer_outlined,
        p.accent,
        'Session cooldown gate',
      ),
      _ => (Icons.account_tree_outlined, p.muted, 'Stored condition'),
    };
    return Row(
      children: [
        Container(
          padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 4),
          decoration: BoxDecoration(
            color: p.tint(color, 0.16),
            borderRadius: BorderRadius.circular(LockinRadius.pill),
            border: Border.all(color: color.withValues(alpha: 0.42)),
          ),
          child: Row(
            mainAxisSize: MainAxisSize.min,
            children: [
              Icon(icon, size: 13, color: color),
              const SizedBox(width: 5),
              Text(
                group,
                style: LockinType.caption(p)
                    .copyWith(color: color, fontSize: 11, letterSpacing: 1.0),
              ),
            ],
          ),
        ),
        const SizedBox(width: 8),
        Expanded(
          child: Text(
            sub,
            maxLines: 1,
            overflow: TextOverflow.ellipsis,
            style: LockinType.small(p).copyWith(fontSize: 12),
          ),
        ),
        if (writable)
          LockinButton(
            key: const Key('nested-add'),
            label: 'Add',
            kind: LockinButtonKind.secondary,
            onPressed: onOpenAdd,
          ),
      ],
    );
  }
}

/// Left vertical flow trunk line with crisp `AND` / `OR` joiner pill.
class FlowTrunkJoiner extends StatelessWidget {
  const FlowTrunkJoiner({super.key, required this.group});

  final String group;

  @override
  Widget build(BuildContext context) {
    final p = LockinPalette.of(context);
    final isOr = group.toUpperCase() == 'ANY';
    final color = isOr ? p.info : p.accent;
    return Padding(
      padding: const EdgeInsets.only(left: 17),
      child: Row(
        children: [
          Column(
            mainAxisSize: MainAxisSize.min,
            children: [
              Container(
                width: 2,
                height: 7,
                color: color.withValues(alpha: 0.45),
              ),
              Container(
                width: 6,
                height: 6,
                decoration: BoxDecoration(
                  color: color.withValues(alpha: 0.75),
                  shape: BoxShape.circle,
                ),
              ),
              Container(
                width: 2,
                height: 7,
                color: color.withValues(alpha: 0.45),
              ),
            ],
          ),
          const SizedBox(width: 8),
          Container(
            padding: const EdgeInsets.symmetric(horizontal: 7, vertical: 1.5),
            decoration: BoxDecoration(
              color: p.tint(color, 0.12),
              borderRadius: BorderRadius.circular(LockinRadius.pill),
              border: Border.all(color: color.withValues(alpha: 0.35)),
            ),
            child: Text(
              isOr ? 'OR' : 'AND',
              style: LockinType.caption(p)
                  .copyWith(fontSize: 9.5, color: color, letterSpacing: 0.9),
            ),
          ),
        ],
      ),
    );
  }
}

/// Clean L-branch rail connecting nested group children to their parent trunk.
class FlowBranchRail extends StatelessWidget {
  const FlowBranchRail({super.key, required this.depth, required this.child});

  final int depth;
  final Widget child;

  @override
  Widget build(BuildContext context) {
    if (depth <= 0) return child;
    final p = LockinPalette.of(context);
    return Padding(
      padding: EdgeInsets.only(left: (depth - 1) * 12.0 + 14.0, top: 4),
      child: CustomPaint(
        painter: _BranchRailPainter(color: p.accent.withValues(alpha: 0.45)),
        child: Padding(padding: const EdgeInsets.only(left: 14), child: child),
      ),
    );
  }
}

class _BranchRailPainter extends CustomPainter {
  const _BranchRailPainter({required this.color});

  final Color color;

  @override
  void paint(Canvas canvas, Size size) {
    final paint = Paint()
      ..color = color
      ..strokeWidth = 1.8
      ..style = PaintingStyle.stroke
      ..strokeCap = StrokeCap.round;
    final elbowY = (size.height * 0.5).clamp(14.0, 22.0);
    final path = Path()
      ..moveTo(4, 0)
      ..lineTo(4, elbowY - 5)
      ..quadraticBezierTo(4, elbowY, 9, elbowY)
      ..lineTo(13, elbowY);
    canvas.drawPath(path, paint);
  }

  @override
  bool shouldRepaint(_BranchRailPainter old) => old.color != color;
}

/// Compact inline stepper inside a flow node (avoids triple-nested cards).
class FlowCompactStepper extends StatelessWidget {
  const FlowCompactStepper({
    super.key,
    required this.label,
    required this.value,
    required this.hint,
    required this.onMinus,
    required this.onPlus,
  });

  final String label, value, hint;
  final VoidCallback onMinus, onPlus;

  @override
  Widget build(BuildContext context) {
    final p = LockinPalette.of(context);
    return Container(
      padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 11),
      decoration: BoxDecoration(
        color: p.surfaceHigh.withValues(alpha: 0.55),
        borderRadius: BorderRadius.circular(10),
        border: Border.all(color: p.line),
      ),
      child: Row(
        children: [
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(
                  label.toUpperCase(),
                  style: LockinType.caption(p).copyWith(fontSize: 10),
                ),
                const SizedBox(height: 4),
                Text(
                  value,
                  maxLines: 1,
                  style: LockinType.numeral(p).copyWith(fontSize: 22),
                ),
                const SizedBox(height: 3),
                Text(
                  hint,
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: LockinType.small(p).copyWith(fontSize: 11.5),
                ),
              ],
            ),
          ),
          _stepBtn(p, Icons.remove, onMinus),
          const SizedBox(width: 6),
          _stepBtn(p, Icons.add, onPlus),
        ],
      ),
    );
  }

  Widget _stepBtn(LockinPalette p, IconData icon, VoidCallback onTap) {
    final radius = BorderRadius.circular(10);
    return Material(
      color: p.surface,
      shape: RoundedRectangleBorder(
        borderRadius: radius,
        side: BorderSide(color: p.line),
      ),
      child: InkWell(
        onTap: onTap,
        borderRadius: radius,
        child: SizedBox(
          width: 36,
          height: 36,
          child: Icon(icon, color: p.text, size: 18),
        ),
      ),
    );
  }
}
