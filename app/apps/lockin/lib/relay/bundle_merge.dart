import 'package:fixnum/fixnum.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:protobuf/protobuf.dart';

part 'bundle_body.dart';
part 'bundle_contest.dart';
part 'bundle_sections.dart';
part 'bundle_strict.dart';

const activeLevelClockId = 'lockin.active-level';
const guardTag = 'lockin.guard';
const phoneSkinPrefix = 'lockin.phone.';

const sectionSettings = 'lockin.section.settings';
const sectionNetwork = 'lockin.section.network';
const sectionWeb = 'lockin.section.web';
const sectionScreenWatch = 'lockin.section.screen-watch';
const sectionDriving = 'lockin.section.driving';
const sectionDownload = 'lockin.section.download';
const sectionBrowsers = 'lockin.section.browsers';
const sectionSurfaces = 'lockin.section.surfaces';
const sectionCalendar = 'lockin.section.calendar';
const sectionSettingsGuard = 'lockin.section.settings-guard';
const sectionAppCatalog = 'lockin.section.app-catalog';
const sectionApps = 'lockin.section.apps';
const sectionContext = 'lockin.section.context';

const entryPlace = 'place';
const entryNetwork = 'network';
const entryBluetooth = 'bluetooth';
const entryEssential = 'apps.essential';
const entryPinned = 'apps.pinned';
const entryUserOpen = 'apps.user-open';
const entryDismissed = 'apps.dismissed';

/// Reconciles concurrent policy bundles without losing a field.
///
/// This is a port of `lockin_sync::merge::merge_bundles`. Keep the two in step.
///
/// The later edit time wins, including a protection turn-on and a turn-off.
/// The same millisecond uses the higher counter, then the device id. A real
/// edit time beats a counter-only stamp. When neither copy has an edit time,
/// the more blocking copy wins, and a turn-off note does not travel onto a
/// device that stayed on. Sections, places, and app-id sets use the same time
/// contest. Document revision does not choose a section.
PolicyBundle mergeBundles(PolicyBundle local, PolicyBundle remote) {
  final localClocks = _clockMap(local);
  final remoteClocks = _clockMap(remote);
  final localTombs = _tombMap(local);
  final remoteTombs = _tombMap(remote);
  final clocks = <ItemClock>[];
  final tombstones = <Tombstone>[];

  List<T> collect<T extends GeneratedMessage>(
    ItemKind kind,
    List<T> localItems,
    List<T> remoteItems,
    String Function(T) idOf, {
    bool? Function(T candidate, _Stamp cand, T existing, _Stamp exist)? prefer,
    void Function(T kept, T other)? tighten,
  }) {
    return _collect(
      kind,
      localItems,
      remoteItems,
      idOf,
      localClocks,
      remoteClocks,
      localTombs,
      remoteTombs,
      clocks,
      tombstones,
      prefer: prefer,
      tighten: tighten,
    );
  }

  T? section<T extends GeneratedMessage>(
    String id,
    T? localValue,
    T? remoteValue,
  ) {
    return _mergeSection(
      id,
      localValue,
      remoteValue,
      localClocks,
      remoteClocks,
      localTombs,
      remoteTombs,
      clocks,
      tombstones,
    );
  }

  List<String> ids(
    String prefix,
    List<String> localIds,
    List<String> remoteIds,
  ) {
    return _mergeIds(
      prefix,
      localIds,
      remoteIds,
      localClocks,
      remoteClocks,
      localTombs,
      remoteTombs,
      clocks,
      tombstones,
    );
  }

  final flows = collect(
    ItemKind.ITEM_KIND_FLOW,
    local.flows,
    remote.flows,
    (flow) => flow.id,
    prefer: _preferEnabledFlow,
  );
  final profiles = collect(
    ItemKind.ITEM_KIND_PROFILE,
    local.profiles,
    remote.profiles,
    (profile) => profile.id,
  );
  final extensions = collect(
    ItemKind.ITEM_KIND_EXTENSION,
    local.extensions,
    remote.extensions,
    (installed) => installed.hasManifest() ? installed.manifest.id : '',
  );
  final upstreams = collect(
    ItemKind.ITEM_KIND_UPSTREAM,
    local.upstreams,
    remote.upstreams,
    (upstream) => upstream.id,
  );
  final nightPlans = collect(
    ItemKind.ITEM_KIND_NIGHT_PLAN,
    local.nightPlans,
    remote.nightPlans,
    (plan) => plan.id,
  );
  final mergedCats = collect(
    ItemKind.ITEM_KIND_CATEGORY,
    local.categories.categories,
    remote.categories.categories,
    (category) => category.id,
  );
  final mergedLevels = collect(
    ItemKind.ITEM_KIND_COMMITMENT_LEVEL,
    local.commitment.levels,
    remote.commitment.levels,
    (level) => level.id,
    tighten: _tightenLevel,
  );
  final mergedLists = collect(
    ItemKind.ITEM_KIND_APP_LIST,
    local.apps.appLists,
    remote.apps.appLists,
    (list) => list.id,
  );

  final remoteWins = remote.revision >= local.revision;
  final merged = PolicyBundle(revision: Int64.ZERO);

  if (local.hasCategories() || remote.hasCategories()) {
    final base = (local.hasCategories() ? local.categories : remote.categories)
        .deepCopy();
    final localRev = local.hasCategories()
        ? local.categories.revision
        : Int64.ZERO;
    final remoteRev = remote.hasCategories()
        ? remote.categories.revision
        : Int64.ZERO;
    base.revision = localRev > remoteRev ? localRev : remoteRev;
    base.categories
      ..clear()
      ..addAll(mergedCats);
    merged.categories = base;
  }

  if (local.hasCommitment() || remote.hasCommitment()) {
    merged.commitment = _mergeCommitment(
      local: local,
      remote: remote,
      levels: mergedLevels,
      remoteWins: remoteWins,
      localClocks: localClocks,
      remoteClocks: remoteClocks,
      clocks: clocks,
    );
  }

  if (local.hasApps() || remote.hasApps()) {
    final apps =
        section(
          sectionApps,
          local.hasApps() ? _appsScalars(local.apps) : null,
          remote.hasApps() ? _appsScalars(remote.apps) : null,
        ) ??
        AppsConfig();
    apps.appLists
      ..clear()
      ..addAll(mergedLists);
    apps.essentialAppIds
      ..clear()
      ..addAll(
        ids(
          entryEssential,
          local.apps.essentialAppIds,
          remote.apps.essentialAppIds,
        ),
      );
    apps.pinnedOpenAppIds
      ..clear()
      ..addAll(
        ids(
          entryPinned,
          local.apps.pinnedOpenAppIds,
          remote.apps.pinnedOpenAppIds,
        ),
      );
    apps.userOpenAppIds
      ..clear()
      ..addAll(
        ids(
          entryUserOpen,
          local.apps.userOpenAppIds,
          remote.apps.userOpenAppIds,
        ),
      );
    apps.dismissedOpenAppIds
      ..clear()
      ..addAll(
        ids(
          entryDismissed,
          local.apps.dismissedOpenAppIds,
          remote.apps.dismissedOpenAppIds,
        ),
      );
    merged.apps = apps;
  }

  final overrides = <String, DeviceLocalOverrides>{
    for (final entry in local.deviceOverrides.entries)
      entry.key: entry.value.deepCopy(),
  };
  for (final entry in remote.deviceOverrides.entries) {
    final have = overrides[entry.key];
    if (have == null || entry.value.lamport >= have.lamport) {
      overrides[entry.key] = entry.value.deepCopy();
    }
  }
  merged.deviceOverrides.addAll(overrides);

  final screenWatch = section(
    sectionScreenWatch,
    local.hasScreenWatch() ? local.screenWatch : null,
    remote.hasScreenWatch() ? remote.screenWatch : null,
  );
  if (screenWatch != null) merged.screenWatch = screenWatch;
  final network = section(
    sectionNetwork,
    local.hasNetwork() ? local.network : null,
    remote.hasNetwork() ? remote.network : null,
  );
  if (network != null) merged.network = network;
  final settings = section(
    sectionSettings,
    local.hasSettings() ? local.settings : null,
    remote.hasSettings() ? remote.settings : null,
  );
  if (settings != null) merged.settings = settings;
  final browsers = section(
    sectionBrowsers,
    local.hasBrowsers() ? local.browsers : null,
    remote.hasBrowsers() ? remote.browsers : null,
  );
  if (browsers != null) merged.browsers = browsers;
  final catalog = section(
    sectionAppCatalog,
    local.hasAppCatalog() ? local.appCatalog : null,
    remote.hasAppCatalog() ? remote.appCatalog : null,
  );
  if (catalog != null) merged.appCatalog = catalog;
  final web = section(
    sectionWeb,
    local.hasWeb() ? local.web : null,
    remote.hasWeb() ? remote.web : null,
  );
  if (web != null) merged.web = web;
  final settingsGuard = section(
    sectionSettingsGuard,
    local.hasSettingsGuard() ? local.settingsGuard : null,
    remote.hasSettingsGuard() ? remote.settingsGuard : null,
  );
  if (settingsGuard != null) merged.settingsGuard = settingsGuard;
  final surfaces = section(
    sectionSurfaces,
    local.hasSurfaces() ? local.surfaces : null,
    remote.hasSurfaces() ? remote.surfaces : null,
  );
  if (surfaces != null) merged.surfaces = surfaces;
  final context = _mergeContext(
    local,
    remote,
    localClocks,
    remoteClocks,
    localTombs,
    remoteTombs,
    clocks,
    tombstones,
  );
  if (context != null) merged.context = context;
  final calendar = section(
    sectionCalendar,
    local.hasCalendar() ? local.calendar : null,
    remote.hasCalendar() ? remote.calendar : null,
  );
  if (calendar != null) merged.calendar = calendar;
  final download = section(
    sectionDownload,
    local.hasDownloadProtection() ? local.downloadProtection : null,
    remote.hasDownloadProtection() ? remote.downloadProtection : null,
  );
  if (download != null) merged.downloadProtection = download;
  final driving = section(
    sectionDriving,
    local.hasDriving() ? local.driving : null,
    remote.hasDriving() ? remote.driving : null,
  );
  if (driving != null) merged.driving = driving;

  merged.flows.addAll(flows);
  merged.profiles.addAll(profiles);
  merged.extensions.addAll(extensions);
  merged.upstreams.addAll(upstreams);
  merged.nightPlans.addAll(nightPlans);
  merged.clocks.addAll(clocks);
  merged.tombstones.addAll(tombstones);

  // List order and the revision are not edits. Comparing the raw messages
  // treated a reorder as a new bundle, so each device bumped and woke the other.
  if (samePolicyBody(merged, remote)) {
    merged.revision = remote.revision;
  } else if (samePolicyBody(merged, local)) {
    merged.revision = local.revision;
  } else {
    merged.revision =
        (local.revision > remote.revision ? local.revision : remote.revision) +
        1;
  }
  return merged;
}
