import 'package:flutter/material.dart';

import '../../colors.dart';
import '../../lockin_button.dart';
import '../../lockin_card.dart';
import '../../lockin_list.dart';
import '../../lockin_pill.dart';
import '../../lockin_scaffold.dart';
import '../../type.dart';

/// One stored level, already sorted for the screen. Off is first.
class LevelLine {
  const LevelLine({
    required this.id,
    required this.title,
    required this.summary,
    required this.rank,
    this.active = false,
    this.pinned = false,
    this.kept = false,
    this.canRename = true,
  });

  final String id;
  final String title;
  final String summary;
  final int rank;
  final bool active;

  /// Off stays in front. It has no rank controls.
  final bool pinned;

  /// Off, the device lock, and the active level cannot be deleted.
  final bool kept;
  final bool canRename;
}

/// The levels a person can add, rename, rank, and turn on.
class LevelsScreen extends StatelessWidget {
  const LevelsScreen({
    super.key,
    required this.levels,
    this.onBack,
    this.onAdd,
    this.onSelect,
    this.onRename,
    this.onDelete,
    this.onMoveUp,
    this.onMoveDown,
    this.fault,
  });

  final List<LevelLine> levels;
  final VoidCallback? onBack;
  final VoidCallback? onAdd;
  final ValueChanged<String>? onSelect;
  final ValueChanged<String>? onRename;
  final ValueChanged<String>? onDelete;
  final ValueChanged<String>? onMoveUp;
  final ValueChanged<String>? onMoveDown;
  final String? fault;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final add = onAdd;
    final problem = fault;
    return LockinScaffold(
      title: 'Levels',
      onBack: onBack,
      footer: add == null
          ? null
          : SizedBox(
              width: double.infinity,
              child: LockinButton(
                label: 'Add a level',
                icon: Icons.add_rounded,
                kind: LockinButtonKind.secondary,
                onPressed: add,
              ),
            ),
      body: LockinList(
        children: [
          Text(
            'A stricter level turns on now. A looser one waits. Off stays first.',
            style: LockinType.body(palette),
          ),
          if (problem != null)
            Text(
              problem,
              style: LockinType.body(palette).copyWith(color: palette.danger),
            ),
          for (var index = 0; index < levels.length; index++)
            _LevelCard(
              line: levels[index],
              canMoveUp:
                  !levels[index].pinned &&
                  index > 0 &&
                  !levels[index - 1].pinned,
              canMoveDown: !levels[index].pinned && index + 1 < levels.length,
              onSelect: onSelect,
              onRename: onRename,
              onDelete: onDelete,
              onMoveUp: onMoveUp,
              onMoveDown: onMoveDown,
            ),
        ],
      ),
    );
  }
}

class _LevelCard extends StatelessWidget {
  const _LevelCard({
    required this.line,
    required this.canMoveUp,
    required this.canMoveDown,
    this.onSelect,
    this.onRename,
    this.onDelete,
    this.onMoveUp,
    this.onMoveDown,
  });

  final LevelLine line;
  final bool canMoveUp;
  final bool canMoveDown;
  final ValueChanged<String>? onSelect;
  final ValueChanged<String>? onRename;
  final ValueChanged<String>? onDelete;
  final ValueChanged<String>? onMoveUp;
  final ValueChanged<String>? onMoveDown;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final summary = line.summary.trim();
    final select = onSelect;
    final actions = <Widget>[
      if (canMoveUp && onMoveUp != null)
        _Action(label: 'Up', onTap: () => onMoveUp!(line.id)),
      if (canMoveDown && onMoveDown != null)
        _Action(label: 'Down', onTap: () => onMoveDown!(line.id)),
      if (line.canRename && onRename != null)
        _Action(label: 'Rename', onTap: () => onRename!(line.id)),
      if (!line.kept && onDelete != null)
        _Action(label: 'Delete', danger: true, onTap: () => onDelete!(line.id)),
    ];
    return LockinCard(
      padding: const EdgeInsets.fromLTRB(16, 14, 16, 10),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          InkWell(
            onTap: line.active || select == null ? null : () => select(line.id),
            child: Row(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Expanded(
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      Text(line.title, style: LockinType.title(palette)),
                      if (summary.isNotEmpty) ...[
                        const SizedBox(height: 2),
                        Text(summary, style: LockinType.small(palette)),
                      ],
                      const SizedBox(height: 4),
                      Text(
                        line.pinned ? 'Pinned' : 'Rank ${line.rank}',
                        style: LockinType.small(palette),
                      ),
                    ],
                  ),
                ),
                if (line.active)
                  const LockinPill(label: 'On', tone: LockinTone.ok, dot: true)
                else
                  Icon(Icons.chevron_right_rounded, color: palette.faint),
              ],
            ),
          ),
          if (actions.isNotEmpty)
            Padding(
              padding: const EdgeInsets.only(top: 4),
              child: Wrap(spacing: 4, children: actions),
            ),
        ],
      ),
    );
  }
}

class _Action extends StatelessWidget {
  const _Action({
    required this.label,
    required this.onTap,
    this.danger = false,
  });

  final String label;
  final VoidCallback onTap;
  final bool danger;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    return InkWell(
      onTap: onTap,
      child: Padding(
        padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 6),
        child: Text(
          label,
          style: LockinType.small(palette)
              .copyWith(color: danger ? palette.danger : palette.accent),
        ),
      ),
    );
  }
}
