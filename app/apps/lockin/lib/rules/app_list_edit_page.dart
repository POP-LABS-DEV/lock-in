import 'dart:async';

import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

import '../data/edit_result.dart';
import '../data/providers.dart';
import 'app_lists_page.dart';
import 'cross_device_apps.dart';
import 'decode.dart';
import 'edit_outcome.dart';

class AppListEditPage extends ConsumerStatefulWidget {
  const AppListEditPage({super.key, this.listId});

  final String? listId;

  @override
  ConsumerState<AppListEditPage> createState() => _AppListEditPageState();
}

class _AppListEditPageState extends ConsumerState<AppListEditPage> {
  AppListDefinition? _list;
  List<RuleTarget> _apps = const [];
  Map<String, List<String>> _categories = const {};
  String? _note;
  bool _ready = false;
  bool _busy = false;
  bool _missing = false;

  @override
  void initState() {
    super.initState();
    unawaited(_load());
  }

  Future<void> _load() async {
    try {
      final bundleBytes = await ref.read(policyRepoProvider).readBundle();
      final profileBytes = await ref.read(policyRepoProvider).readAppProfiles();
      final apps = await loadBlockableApps(ref);
      final lists = await listsForBundle(decodeBundle(bundleBytes));
      final id = widget.listId;
      AppListDefinition? list;
      if (id != null && id.isNotEmpty) {
        for (final item in lists) {
          if (item.id == id) list = item;
        }
      }
      if (!mounted) return;
      setState(() {
        _apps = apps;
        _categories = appCategories(profileBytes);
        _list = list;
        _missing = id != null && id.isNotEmpty && list == null;
        _ready = true;
      });
    } catch (error) {
      if (!mounted) return;
      setState(() {
        _ready = true;
        _note = 'This list was not loaded. $error';
      });
    }
  }

  Future<String?> _finish(EditResult result, String what) async {
    if (result.challengeId != null) {
      final done = await openHeldEdit(context, result);
      if (!mounted) return null;
      if (!done) return 'The list stays as it was until that check passes.';
      context.pop(true);
      return null;
    }
    if (result.kind != null) {
      openGrant(context, result.kind!);
      return '$what needs a grant.';
    }
    final line = refusalLine(result, what);
    if (line != null) return line;
    if (mounted) context.pop(true);
    return null;
  }

  Future<String?> _save(AppListDefinition list) async {
    setState(() => _busy = true);
    try {
      final result = await ref
          .read(policyRepoProvider)
          .saveAppList(
            list.writeToBuffer(),
            DateTime.now().millisecondsSinceEpoch,
          );
      if (!mounted) return null;
      return await _finish(result, 'App list');
    } finally {
      if (mounted) setState(() => _busy = false);
    }
  }

  Future<String?> _delete() async {
    final id = _list?.id;
    if (id == null || id.isEmpty) return 'This list has no id.';
    setState(() => _busy = true);
    try {
      final result = await ref
          .read(policyRepoProvider)
          .deleteAppList(id, DateTime.now().millisecondsSinceEpoch);
      if (!mounted) return null;
      return await _finish(result, 'App list');
    } finally {
      if (mounted) setState(() => _busy = false);
    }
  }

  @override
  Widget build(BuildContext context) {
    if (!_ready) {
      return AppListEditScreen(
        installed: const [],
        note: 'Loading this list.',
        busy: true,
        onBack: () => context.pop(),
        onSave: (_) async => null,
      );
    }
    if (_missing) {
      return AppListEditScreen(
        installed: _apps,
        categories: _categories,
        note: 'That app list is gone.',
        onBack: () => context.pop(),
        onSave: (_) async => 'That app list is gone.',
      );
    }
    return AppListEditScreen(
      existing: _list,
      installed: _apps,
      categories: _categories,
      note: _note,
      busy: _busy,
      onBack: () => context.pop(),
      onSave: _save,
      onDelete: _list == null || _list!.builtin ? null : _delete,
    );
  }
}
