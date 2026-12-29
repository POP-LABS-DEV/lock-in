import 'dart:async';
import 'dart:typed_data';

import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:lockin_enforcer/lockin_enforcer.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

import '../data/providers.dart';
import 'edit_outcome.dart';
import 'app_lists_page.dart';
import 'cross_device_apps.dart';
import 'decode.dart';
import 'domain_catalog.dart';
import 'installed.dart';
import 'pack_options.dart';
import 'service_catalog.dart';
import 'site_favicon_cache.dart';

/// Returns app IDs targeted by enabled flows, matching Review's `hasRule` set.
Set<String> ruledAppPackages(PolicyBundle bundle) {
  final ruled = <String>{};
  for (final flow in bundle.flows) {
    if (!flow.enabled) continue;
    for (final sel in flow.selects) {
      if (sel.kind == 'app' && sel.key.isNotEmpty) {
        ruled.add(sel.key);
      }
    }
  }
  return ruled;
}

class PickTargetsPage extends ConsumerStatefulWidget {
  const PickTargetsPage({
    super.key,
    this.initial = const [],
    this.localOnly = false,
  });

  final List<RuleTarget> initial;
  final bool localOnly;

  @override
  ConsumerState<PickTargetsPage> createState() => _PickTargetsPageState();
}

class _PickTargetsPageState extends ConsumerState<PickTargetsPage> {
  List<RuleTarget> _apps = const [];
  List<RuleTarget> _surfaces = const [];
  List<RuleTarget> _categories = const [];
  List<AppListDefinition> _appLists = const [];
  Map<String, List<String>> _appCategories = const {};
  DomainCatalog? _domainCatalog;
  Map<String, List<String>> _listAllows = const {};
  Set<String> _ruledAppIds = const {};
  final Map<String, Uint8List> _siteIcons = {};
  final Set<String> _nsfwHosts = {};
  Map<String, Uint8List> _appIcons = const {};
  String? _note;
  bool _ready = false;

  @override
  void initState() {
    super.initState();
    unawaited(_load());
  }

  Future<void> _load() async {
    try {
      final appsBytes = await ref.read(deviceRepoProvider).installedApps();
      final bundleBytes = await ref.read(policyRepoProvider).readBundle();
      final parsedApps = decodeApps(appsBytes);
      final bundle = decodeBundle(bundleBytes);
      final catalog = extractDomainCatalog(bundle);
      final local = [for (final app in parsedApps.apps) installedTarget(app)];
      if (widget.localOnly) {
        final appIcons = <String, Uint8List>{
          for (final a in local)
            if (a.image != null && a.image!.isNotEmpty) a.id: a.image!,
        };
        if (!mounted) return;
        setState(() {
          _apps = local;
          _appIcons = appIcons;
          _domainCatalog = catalog;
          _listAllows = _allowsOf(bundle);
          _ready = true;
        });
        unawaited(_resolveSiteIcons(catalog, appIcons));
        return;
      }
      final profileBytes = await ref.read(policyRepoProvider).readAppProfiles();
      final synced = await loadSyncedDeviceApps(ref);
      final services = await loadServiceCatalog();
      final surfaces = [
        ...extractSurfaces(bundle),
        ...socialAppSurfaces(bundle),
      ];
      final categories = extractCategories(bundle);
      final appLists = await listsForBundle(bundle);

      final linked = blockableApps(
        local: local,
        synced: synced.apps,
        selfDeviceId: synced.selfDeviceId,
        linuxDesktop: isDesktopHost,
      );
      final seenIds = <String>{for (final target in linked) target.id};

      // Append cross-platform services from catalog/services.json that aren't
      // already represented locally or on a linked device.
      final serviceTargets = <RuleTarget>[];
      for (final service in services) {
        final alreadyListed =
            service.androidPackages.any(seenIds.contains) ||
            service.linuxApps.any(seenIds.contains);
        if (alreadyListed) continue;
        final canonical = isDesktopHost
            ? (service.linuxApps.isNotEmpty
                  ? service.linuxApps.first
                  : (service.androidPackages.isNotEmpty
                        ? service.androidPackages.first
                        : ''))
            : (service.androidPackages.isNotEmpty
                  ? service.androidPackages.first
                  : (service.linuxApps.isNotEmpty
                        ? service.linuxApps.first
                        : ''));
        if (canonical.isEmpty || !seenIds.add(canonical)) continue;
        serviceTargets.add(
          RuleTarget(
            name: service.label,
            package: canonical,
            detail: canonical,
            badge: 'All devices',
            icon: service.icon.isEmpty
                ? Icons.apps_outlined
                : PopularTargets.iconNamed(service.icon),
          ),
        );
      }
      serviceTargets.sort(
        (a, b) => a.name.toLowerCase().compareTo(b.name.toLowerCase()),
      );

      final appIcons = <String, Uint8List>{
        for (final app in linked)
          if (app.image != null && app.image!.isNotEmpty) app.id: app.image!,
      };
      if (!mounted) return;
      setState(() {
        _apps = [...linked, ...serviceTargets];
        _appIcons = appIcons;
        _surfaces = surfaces;
        _categories = categories;
        _appLists = appLists;
        _appCategories = appCategories(profileBytes);
        _domainCatalog = catalog;
        _listAllows = _allowsOf(bundle);
        _ruledAppIds = ruledAppPackages(bundle);
        _ready = true;
      });
      unawaited(_resolveSiteIcons(catalog, appIcons));
    } catch (error) {
      if (!mounted) return;
      setState(() {
        _ready = true;
        _note =
            'Installed apps were not loaded. $error You can still type a package name.';
      });
    }
  }

  Map<String, List<String>> _allowsOf(PolicyBundle bundle) {
    if (!bundle.hasWeb()) return const {};
    return {
      for (final list in bundle.web.lists)
        if (list.id.isNotEmpty) list.id: list.allowedHosts.toList(),
    };
  }

  Future<bool> _saveListAllows(RuleTarget list, List<String> hosts) async {
    try {
      final bundle = decodeBundle(
        await ref.read(policyRepoProvider).readBundle(),
      );
      final web = bundle.hasWeb() ? bundle.web.deepCopy() : WebConfig();
      final slug = list.package.isEmpty ? list.id : list.package;
      final index = web.lists.indexWhere((row) => row.id == slug);
      if (index >= 0) {
        final existing = web.lists[index];
        final stub =
            existing.url.isEmpty &&
            existing.hostCount == 0 &&
            existing.description.isEmpty &&
            existing.contentSha256.isEmpty;
        if (hosts.isEmpty && stub) {
          web.lists.removeAt(index);
        } else {
          web.lists[index] = existing.deepCopy()
            ..title = existing.title.isEmpty ? list.name : existing.title
            ..allowedHosts.clear()
            ..allowedHosts.addAll(hosts);
        }
      } else if (hosts.isNotEmpty) {
        web.lists.add(
          BlocklistSubscription(
            id: slug,
            title: list.name,
            allowedHosts: hosts,
          ),
        );
      }
      final result = await ref
          .read(policyRepoProvider)
          .applyWebConfig(web.writeToBuffer());
      if (!mounted) return false;
      if (result.challengeId != null && result.challengeId!.isNotEmpty) {
        await openHeldEdit(context, result);
        if (mounted) await _load();
        return false;
      }
      if (!result.ok) {
        setState(() {
          _note =
              refusalLine(result, 'List exceptions') ??
              'List exceptions were not saved.';
        });
        return false;
      }
      if (mounted) await _load();
      return true;
    } catch (error) {
      if (mounted) {
        setState(() => _note = 'List exceptions were not saved. $error');
      }
      return false;
    }
  }

  Future<void> _resolveSiteIcons(
    DomainCatalog catalog,
    Map<String, Uint8List> appIcons, {
    Iterable<String> extraHosts = const [],
  }) async {
    final hosts = <String>{
      for (final t in widget.initial)
        if (t.kind == 'host' && t.id.isNotEmpty) t.id,
      for (final e in catalog.popular)
        if (e.domain.isNotEmpty) e.domain,
      ...extraHosts,
    };
    if (hosts.isEmpty) return;
    final resolved = await loadSafeWebsiteIcons(ref, hosts, appIcons: appIcons);
    if (!mounted) return;
    if (resolved.icons.isEmpty && resolved.nsfwHosts.isEmpty) return;
    setState(() {
      _siteIcons.addAll(resolved.icons);
      _nsfwHosts.addAll(resolved.nsfwHosts);
    });
  }

  RuleTarget _enrichHostTarget(RuleTarget target) {
    if (target.kind != 'host') return target;
    final norm = normalizeWebsiteHost(target.id);
    final isNsfw =
        _nsfwHosts.contains(target.id) ||
        (norm != null && _nsfwHosts.contains(norm)) ||
        isSuspectedNsfwHostLocal(target.id);
    final img = isNsfw
        ? null
        : (_siteIcons[target.id] ??
              (norm != null ? _siteIcons[norm] : null) ??
              lookupAppIcon(_appIcons, target.id) ??
              target.image);
    return RuleTarget(
      name: target.name,
      package: target.package,
      detail: target.detail,
      badge: target.badge,
      kind: target.kind,
      extensionId: target.extensionId,
      icon: targetIconFor(
        kind: 'host',
        id: target.id,
        title: target.name,
        suspectedNsfw: isNsfw,
      ),
      image: img,
    );
  }

  Future<void> _manageLists() async {
    await context.push('/rules/app-lists');
    if (mounted) await _load();
  }

  @override
  Widget build(BuildContext context) {
    final installed = {for (final app in _apps) app.id};
    final custom = [
      for (final target in widget.initial)
        if (!installed.contains(target.id)) _enrichHostTarget(target),
    ];
    final catalog = _domainCatalog ?? const DomainCatalog();
    return PickTargetScreen(
      apps: _apps,
      surfaces: _surfaces,
      categories: _categories,
      appLists: _appLists,
      domains: catalog.all
          .map<RuleTarget>(
            (e) => _enrichHostTarget(
              RuleTarget(
                name: e.displayName,
                package: e.domain,
                detail: e.source,
                kind: 'host',
                icon: targetIconFor(
                  kind: 'host',
                  id: e.domain,
                  title: e.displayName,
                ),
              ),
            ),
          )
          .toList(),
      onDomainAdded: (host) =>
          unawaited(_resolveSiteIcons(catalog, _appIcons, extraHosts: [host])),
      selectedAppIds: {
        for (final target in widget.initial)
          if (target.kind != 'surface' &&
              target.kind != 'host' &&
              target.kind != 'list' &&
              target.kind != 'category' &&
              target.kind != 'app_list')
            target.id,
      },
      selectedSurfaceIds: {
        for (final target in widget.initial)
          if (target.kind == 'surface') target.id,
      },
      selectedListIds: {
        for (final target in widget.initial)
          if (target.kind == 'list') target.id,
      },
      selectedCategoryIds: {
        for (final target in widget.initial)
          if (target.kind == 'category') target.id,
      },
      selectedDomainIds: {
        for (final target in widget.initial)
          if (target.kind == 'host') target.id,
      },
      selectedAppListIds: {
        for (final target in widget.initial)
          if (target.kind == 'app_list') target.id,
      },
      custom: custom,
      packageField: _ready,
      loadNote: _note,
      onBack: () => context.pop(),
      onSave: (apps, surfaces, lists, categories, domains) => context.pop([
        ...apps,
        ...surfaces,
        ...lists,
        ...categories,
        ...domains,
      ]),
      domainCatalog: catalog,
      appCategories: _appCategories,
      onManageLists: widget.localOnly ? null : () => unawaited(_manageLists()),
      listAllows: _listAllows,
      onListAllows: _saveListAllows,
      ruledAppIds: _ruledAppIds,
    );
  }
}
