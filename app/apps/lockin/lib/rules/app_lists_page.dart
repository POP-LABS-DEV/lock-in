import 'dart:async';
import 'dart:typed_data';

import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

import '../data/providers.dart';
import '../link/browser_offer.dart';
import 'cross_device_apps.dart';
import 'decode.dart';

/// Curated lists for this bundle, with every catalog browser on Browsers.
Future<List<AppListDefinition>> listsForBundle(PolicyBundle bundle) async {
  final lists = mergeAppLists(bundle);
  try {
    final catalog = await loadBrowserCatalog();
    final android = <String>[];
    final linux = <String>[];
    for (final entry in catalog.entries) {
      final List<String>? dest = switch (entry.platform) {
        Platform.PLATFORM_ANDROID => android,
        Platform.PLATFORM_LINUX => linux,
        _ => null,
      };
      if (dest == null) continue;
      dest.addAll(entry.appIds.where((id) => id.isNotEmpty));
    }
    return withCatalogBrowsers(lists, androidIds: android, linuxIds: linux);
  } catch (_) {
    return lists;
  }
}

Map<String, List<String>> appCategories(Uint8List bytes) {
  if (bytes.isEmpty) return const {};
  final AppProfileFile file;
  try {
    file = AppProfileFile.fromBuffer(bytes);
  } catch (_) {
    return const {};
  }
  final categories = <String, List<String>>{};
  for (final profile in file.profiles) {
    if (profile.appId.isEmpty) continue;
    if (profile.pinnedCategoryIds.isNotEmpty) {
      categories[profile.appId] = [...profile.pinnedCategoryIds];
      continue;
    }
    categories[profile.appId] = [
      for (final detection in profile.categories)
        if (detection.categoryId.isNotEmpty) detection.categoryId,
    ];
  }
  return categories;
}

class AppListsPage extends ConsumerStatefulWidget {
  const AppListsPage({super.key});

  @override
  ConsumerState<AppListsPage> createState() => _AppListsPageState();
}

class _AppListsPageState extends ConsumerState<AppListsPage> {
  List<AppListDefinition> _lists = const [];
  List<RuleTarget> _apps = const [];
  Map<String, List<String>> _categories = const {};
  String? _note;

  @override
  void initState() {
    super.initState();
    unawaited(_load());
  }

  Future<void> _load() async {
    try {
      final bundleBytes = await ref.read(policyRepoProvider).readBundle();
      final profileBytes = await ref.read(policyRepoProvider).readAppProfiles();
      final lists = await listsForBundle(decodeBundle(bundleBytes));
      final apps = await loadBlockableApps(ref);
      if (!mounted) return;
      setState(() {
        _apps = apps;
        _lists = lists;
        _categories = appCategories(profileBytes);
        _note = null;
      });
    } catch (error) {
      if (!mounted) return;
      setState(() => _note = 'App lists were not loaded. $error');
    }
  }

  Future<void> _open(String? id) async {
    final location = id == null
        ? '/rules/app-lists/edit'
        : '/rules/app-lists/edit?id=${Uri.encodeQueryComponent(id)}';
    final saved = await context.push<bool>(location);
    if (saved == true && mounted) await _load();
  }

  @override
  Widget build(BuildContext context) {
    return AppListsScreen(
      lists: _lists,
      installed: _apps,
      categories: _categories,
      note: _note,
      onBack: () => context.pop(),
      onCreate: () => unawaited(_open(null)),
      onEdit: (list) => unawaited(_open(list.id)),
    );
  }
}
