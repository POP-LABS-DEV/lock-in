import 'dart:async';
import 'dart:math';

import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

import '../data/commitment_repo.dart';
import '../data/providers.dart';
import '../settings/clock.dart';
import '../settings/settings_page.dart';
import 'facts.dart';
import 'protection_facts.dart';

class LevelsPage extends ConsumerStatefulWidget {
  const LevelsPage({super.key});

  @override
  ConsumerState<LevelsPage> createState() => _LevelsPageState();
}

class _LevelsPageState extends ConsumerState<LevelsPage> {
  Commitment? _commitment;
  String? _fault;
  var _busy = false;

  @override
  void initState() {
    super.initState();
    unawaited(_load());
  }

  int _now() => ref.read(settingsClockProvider)();

  Future<void> _load() async {
    try {
      final bytes = await ref.read(commitmentRepoProvider).read();
      if (!mounted) return;
      setState(() {
        _commitment = decodeCommitment(bytes);
        _fault = null;
      });
    } catch (_) {
      if (!mounted) return;
      setState(() => _fault = 'Could not read levels on this phone.');
    }
  }

  List<CommitmentLevel> _rows(Commitment commitment) {
    final ranked = levelsByRank(commitment).reversed.toList();
    final off = ranked.indexWhere((level) => level.id == offLevelId);
    if (off > 0) {
      ranked.insert(0, ranked.removeAt(off));
    }
    return ranked;
  }

  Future<void> _select(String id) async {
    final commitment = _commitment;
    if (commitment == null || _busy || id == commitment.activeLevelId) return;
    final active = activeLevel(commitment);
    final target = _rows(commitment).where((level) => level.id == id);
    if (active == null || target.isEmpty) return;
    final line = target.first;
    if (line.rank > active.rank) {
      setState(() => _busy = true);
      final result = await ref.read(commitmentRepoProvider).raise(id, _now());
      if (!mounted) return;
      setState(() => _busy = false);
      if (!result.ok) {
        setState(() => _fault = refusalText(result.reason));
        return;
      }
      await _load();
      return;
    }
    if (line.rank >= active.rank) return;
    final path = nfcOnly(active)
        ? '/settings/nfc?to=$id'
        : qrOnly(active)
        ? '/settings/qr?to=$id'
        : '/settings/turn-off?to=$id';
    await context.push(path);
    await _load();
  }

  Future<void> _add() async {
    final commitment = _commitment;
    if (commitment == null || _busy) return;
    final entered = await _ask(heading: 'Add a level');
    if (entered == null || !mounted) return;
    if (entered.title.isEmpty) {
      setState(() => _fault = 'A level needs a name.');
      return;
    }
    final id = _freshId(commitment);
    if (id.isEmpty) {
      setState(() => _fault = 'Could not name that level.');
      return;
    }
    setState(() => _busy = true);
    final result = await ref
        .read(commitmentRepoProvider)
        .insertLevel(id, entered.title, entered.summary);
    if (!mounted) return;
    setState(() => _busy = false);
    if (!result.ok) {
      setState(() => _fault = refusalText(result.reason));
      return;
    }
    await _load();
  }

  Future<void> _rename(String id) async {
    final commitment = _commitment;
    if (commitment == null || _busy || id == offLevelId) return;
    final current = _rows(commitment).where((level) => level.id == id);
    if (current.isEmpty) return;
    final entered = await _ask(
      heading: 'Rename',
      title: current.first.title,
      summary: current.first.summary,
    );
    if (entered == null || !mounted) return;
    if (entered.title.isEmpty) {
      setState(() => _fault = 'A level needs a name.');
      return;
    }
    setState(() => _busy = true);
    final result = await ref
        .read(commitmentRepoProvider)
        .renameLevel(id, entered.title, entered.summary);
    if (!mounted) return;
    setState(() => _busy = false);
    if (!result.ok) {
      setState(() => _fault = refusalText(result.reason));
      return;
    }
    await _load();
  }

  Future<void> _delete(String id) async {
    if (_busy) return;
    final yes = await showDialog<bool>(
      context: context,
      builder: (context) => AlertDialog(
        title: const Text('Delete this level?'),
        actions: [
          TextButton(
            onPressed: () => Navigator.pop(context, false),
            child: const Text('Cancel'),
          ),
          TextButton(
            onPressed: () => Navigator.pop(context, true),
            child: const Text('Delete'),
          ),
        ],
      ),
    );
    if (yes != true || !mounted) return;
    setState(() => _busy = true);
    final result = await ref.read(commitmentRepoProvider).deleteLevel(id);
    if (!mounted) return;
    setState(() => _busy = false);
    if (!result.ok) {
      setState(() => _fault = refusalText(result.reason));
      return;
    }
    await _load();
  }

  Future<void> _move(String id, int delta) async {
    final commitment = _commitment;
    if (commitment == null || _busy) return;
    final rows = _rows(commitment);
    final index = rows.indexWhere((level) => level.id == id);
    final next = index + delta;
    if (index < 0 || next < 0 || next >= rows.length) return;
    if (rows[index].id == offLevelId || rows[next].id == offLevelId) return;
    final order = [for (final level in rows) level.id];
    final swapped = order[index];
    order[index] = order[next];
    order[next] = swapped;
    setState(() => _busy = true);
    final result = await ref.read(commitmentRepoProvider).reorderLevels(order);
    if (!mounted) return;
    setState(() => _busy = false);
    if (!result.ok) {
      setState(() => _fault = refusalText(result.reason));
      return;
    }
    await _load();
  }

  Future<({String title, String summary})?> _ask({
    required String heading,
    String title = '',
    String summary = '',
  }) {
    final titleField = TextEditingController(text: title);
    final summaryField = TextEditingController(text: summary);
    return showDialog<({String title, String summary})>(
      context: context,
      builder: (context) => AlertDialog(
        title: Text(heading),
        content: Column(
          mainAxisSize: MainAxisSize.min,
          children: [
            TextField(
              controller: titleField,
              decoration: const InputDecoration(hintText: 'Name'),
            ),
            TextField(
              controller: summaryField,
              decoration: const InputDecoration(hintText: 'Summary'),
            ),
          ],
        ),
        actions: [
          TextButton(
            onPressed: () => Navigator.pop(context),
            child: const Text('Cancel'),
          ),
          TextButton(
            onPressed: () => Navigator.pop(context, (
              title: titleField.text.trim(),
              summary: summaryField.text.trim(),
            )),
            child: const Text('Save'),
          ),
        ],
      ),
    ).whenComplete(() {
      titleField.dispose();
      summaryField.dispose();
    });
  }

  String _freshId(Commitment commitment) {
    final random = Random.secure();
    for (var attempt = 0; attempt < 8; attempt++) {
      final hex = List.generate(
        4,
        (_) => random.nextInt(256).toRadixString(16).padLeft(2, '0'),
      ).join();
      final id = 'level-$hex';
      if (!commitment.levels.any((level) => level.id == id)) return id;
    }
    return '';
  }

  @override
  Widget build(BuildContext context) {
    final commitment = _commitment;
    if (commitment == null) {
      return LockinScaffold(
        title: 'Levels',
        onBack: () => settingsBack(context),
        body: Center(child: Text(_fault ?? 'Reading this phone.')),
      );
    }
    final rows = _rows(commitment);
    return LevelsScreen(
      onBack: () => settingsBack(context),
      fault: _fault,
      onAdd: _add,
      onSelect: _select,
      onRename: _rename,
      onDelete: _delete,
      onMoveUp: (id) => _move(id, -1),
      onMoveDown: (id) => _move(id, 1),
      levels: [
        for (final level in rows)
          LevelLine(
            id: level.id,
            title: level.title.isEmpty ? level.id : level.title,
            summary: level.summary,
            rank: level.rank,
            active: level.id == commitment.activeLevelId && level.id.isNotEmpty,
            pinned: level.id == offLevelId,
            kept:
                level.id == offLevelId ||
                level.id == deviceLockLevelId ||
                level.id == commitment.activeLevelId,
            canRename: level.id != offLevelId,
          ),
      ],
    );
  }
}
