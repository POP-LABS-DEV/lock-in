import 'package:flutter/material.dart';
import 'package:lockin_proto/lockin_proto.dart';

import '../../colors.dart';
import '../../lockin_button.dart';
import '../../lockin_checkbox.dart';
import '../../lockin_group.dart';
import '../../section_label.dart';
import 'app_list_match.dart';
import 'rule_target.dart';
import 'target_icon.dart';
import 'target_icons.dart';

const appListCategoryChoices = <({String id, String label})>[
  (id: 'social', label: 'Social'),
  (id: 'games', label: 'Games'),
  (id: 'entertainment', label: 'Entertainment'),
  (id: 'communication', label: 'Communication'),
  (id: 'shopping', label: 'Shopping'),
  (id: 'browser', label: 'Browser'),
  (id: 'dating', label: 'Dating'),
  (id: 'gambling', label: 'Gambling'),
];

/// Default built-in curated app lists matching `lockin_policy::default_curated_app_lists`.
///
/// Games also accept Android's game category. The other lists are named
/// packages. Browsers are filled from `catalog/browsers.json` by
/// [withCatalogBrowsers].
List<AppListDefinition> defaultCuratedAppLists() => [
  _curated('social', 'Social Media', const [
    'com.instagram.android',
    'com.instagram.lite',
    'com.instagram.barcelona',
    'com.facebook.katana',
    'com.facebook.lite',
    'com.twitter.android',
    'com.snapchat.android',
    'com.reddit.frontpage',
    'com.pinterest',
    'com.tumblr',
    'com.linkedin.android',
    'org.joinmastodon.android',
    'xyz.blueskyweb.app',
    'com.bereal.ft',
    'com.bd.nproject',
    'com.zhiliaoapp.musically',
    'com.zhiliaoapp.musically.go',
    'com.ss.android.ugc.trill',
  ]),
  _curated(
    'games',
    'Games',
    const [
      'com.roblox.client',
      'com.mojang.minecraftpe',
      'com.epicgames.fortnite',
      'com.supercell.clashofclans',
      'com.supercell.clashroyale',
      'com.supercell.brawlstars',
      'com.tencent.ig',
      'com.activision.callofduty.shooter',
      'com.dts.freefireth',
      'com.innersloth.spacemafia',
      'com.king.candycrushsaga',
      'com.kiloo.subwaysurf',
      'com.miHoYo.GenshinImpact',
      'com.nianticlabs.pokemongo',
      'jp.pokemon.pokemontcgp',
      'com.scopely.monopolygo',
      'com.dreamgames.royalmatch',
      'com.kitkagames.fallbuddies',
      'com.mobile.legends',
      'com.fiogonia.blocks',
      'com.miniclip.eightballpool',
      'air.com.lunime.gachalife',
      'com.valvesoftware.android.steam.community',
    ],
    autoCategoryIds: const ['games'],
    autoMatch: true,
  ),
  _curated('shortform-video', 'Shortform & Video', const [
    'com.google.android.youtube',
    'com.google.android.apps.youtube.kids',
    'com.zhiliaoapp.musically',
    'com.zhiliaoapp.musically.go',
    'com.ss.android.ugc.trill',
    'tv.twitch.android.app',
    'com.kick.mobile',
    'com.netflix.mediaclient',
    'com.disney.disneyplus',
    'com.hulu.plus',
    'com.amazon.avod.thirdpartyclient',
    'com.wbd.stream',
    'com.peacocktv.peacockandroid',
    'com.cbs.app',
    'com.crunchyroll.crunchyroid',
  ]),
  _curated('messaging', 'Messaging', const [
    'com.discord',
    'org.telegram.messenger',
    'com.whatsapp',
    'com.whatsapp.w4b',
    'org.thoughtcrime.securesms',
    'com.facebook.orca',
    'com.facebook.talk',
    'com.Slack',
    'com.tencent.mm',
    'jp.naver.line.android',
    'kik.android',
    'com.viber.voip',
    'com.groupme.android',
    'com.microsoft.teams',
  ]),
  _curated('shopping', 'Shopping', const [
    'com.amazon.mShop.android.shopping',
    'com.ebay.mobile',
    'com.einnovation.temu',
    'com.zzkko',
    'com.alibaba.aliexpresshd',
    'com.contextlogic.wish',
  ]),
  _curated('browsers', 'Browsers', const []),
  _curated('dating', 'Dating', const [
    'com.tinder',
    'com.bumble.app',
    'co.hinge.app',
    'com.grindrapp.android',
    'com.badoo.mobile',
    'com.okcupid.okcupid',
    'com.pof.android',
    'com.affinityapps.blk',
    'com.affinityapps.chispa',
    'com.azarlive.android',
    'com.myyearbook.m',
    'co.yellw.yellowapp',
    'com.dazz.hoop',
  ]),
  _curated('gambling', 'Gambling', const [
    'com.draftkings.sportsbook',
    'com.fanduel.sportsbook',
    'com.playmgm.nj.sports',
    'com.bet365Wrapper.Bet365_Application',
    'com.hardrockdigital.client',
    'com.kalshi.mobile',
    'com.polymarket.android',
  ]),
];

AppListDefinition _curated(
  String id,
  String title,
  List<String> appIds, {
  List<String> autoCategoryIds = const [],
  bool autoMatch = false,
}) {
  return AppListDefinition(
    id: id,
    title: title,
    builtin: true,
    appIds: appIds,
    autoCategoryIds: autoCategoryIds,
    autoMatchEnabled: autoMatch,
  );
}

/// Adds catalog browser ids onto the builtin Browsers list.
///
/// Android ids go in [AppListDefinition.appIds]. Linux ids go in
/// [AppListDefinition.linuxAppIds]. An exclusion already on the list stays off.
List<AppListDefinition> withCatalogBrowsers(
  List<AppListDefinition> lists, {
  required Iterable<String> androidIds,
  required Iterable<String> linuxIds,
}) {
  return [
    for (final list in lists)
      if (list.id == 'browsers' && list.builtin)
        _unionBrowsers(list, androidIds, linuxIds)
      else
        list,
  ];
}

AppListDefinition _unionBrowsers(
  AppListDefinition list,
  Iterable<String> androidIds,
  Iterable<String> linuxIds,
) {
  final next = list.deepCopy();
  next.autoMatchEnabled = false;
  next.autoCategoryIds.clear();
  for (final id in androidIds) {
    if (id.isEmpty ||
        next.appIds.contains(id) ||
        next.excludedAppIds.contains(id)) {
      continue;
    }
    next.appIds.add(id);
  }
  for (final id in linuxIds) {
    if (id.isEmpty ||
        next.linuxAppIds.any(
          (have) => have.toLowerCase() == id.toLowerCase(),
        ) ||
        next.excludedLinuxAppIds.any(
          (have) => have.toLowerCase() == id.toLowerCase(),
        )) {
      continue;
    }
    next.linuxAppIds.add(id);
  }
  return next;
}

/// App lists configured on [bundle], plus any missing built-in curated lists.
List<AppListDefinition> mergeAppLists(PolicyBundle bundle) {
  final lists = bundle.hasApps()
      ? [for (final list in bundle.apps.appLists) list.deepCopy()]
      : <AppListDefinition>[];
  for (final curated in defaultCuratedAppLists()) {
    final index = lists.indexWhere((item) => item.id == curated.id);
    if (index < 0) {
      lists.add(curated);
      continue;
    }
    final existing = lists[index];
    if (!existing.builtin) continue;
    lists[index] = _refreshBuiltin(existing, curated);
  }
  return lists;
}

AppListDefinition _refreshBuiltin(
  AppListDefinition existing,
  AppListDefinition curated,
) {
  final next = existing.deepCopy();
  if (!curated.autoMatchEnabled) {
    next.autoMatchEnabled = false;
    next.autoCategoryIds.clear();
  }
  for (final id in curated.appIds) {
    if (!next.appIds.contains(id) && !next.excludedAppIds.contains(id)) {
      next.appIds.add(id);
    }
  }
  return next;
}

String appListCategoryLabel(String id) {
  for (final cat in appListCategoryChoices) {
    if (cat.id == id) return cat.label;
  }
  return id;
}

String appListSummary(AppListDefinition list, {int? matched}) {
  final count = matched ?? list.appIds.length;
  final parts = <String>[
    '$count ${count == 1 ? 'app' : 'apps'}',
    if (list.excludedAppIds.isNotEmpty)
      '${list.excludedAppIds.length} excluded',
    if (list.autoMatchEnabled && list.autoCategoryIds.isNotEmpty)
      'Matches ${list.autoCategoryIds.map(appListCategoryLabel).join(', ')}',
    if (list.autoMatchEnabled && list.autoCategoryIds.isEmpty) 'Auto-match on',
    list.builtin ? 'Curated' : 'Custom',
  ];
  return parts.join(' · ');
}

/// Drop [package] from the named apps and record it as excluded.
///
/// An exclusion wins over a category match, so taking the name off the list
/// is not enough while auto-match is on.
(List<String>, List<String>) excludePackage(
  List<String> appIds,
  List<String> excluded,
  String package,
) {
  return (
    [
      for (final id in appIds)
        if (id != package) id,
    ],
    [...excluded.where((id) => id != package), package],
  );
}

(List<String>, List<String>) includePackage(
  List<String> appIds,
  List<String> excluded,
  String package,
) {
  return (
    [...appIds.where((id) => id != package), if (package.isNotEmpty) package],
    [
      for (final id in excluded)
        if (id != package) id,
    ],
  );
}

Widget appListMemberIcons(
  Iterable<String> packageIds,
  List<RuleTarget> installed,
) {
  final byId = {for (final app in installed) app.id: app};
  final shown = [
    for (final id in packageIds)
      if (byId[id] != null) byId[id]!,
  ];
  if (shown.isEmpty) return const SizedBox.shrink();
  return Padding(
    padding: const EdgeInsets.only(top: 8),
    child: Wrap(
      spacing: 6,
      runSpacing: 6,
      children: [
        for (final app in shown.take(16))
          TargetIcon(
            name: app.name,
            image: app.image,
            icon: app.icon,
            size: 28,
          ),
      ],
    ),
  );
}

RuleTarget appListTarget(AppListDefinition list) {
  final name = list.title.isEmpty ? list.id : list.title;
  return RuleTarget(
    name: name,
    package: list.id,
    detail: appListSummary(list),
    kind: 'app_list',
    extensionId: 'lockin.builtin.apps',
    icon: targetIconFor(kind: 'app_list', id: list.id, title: name),
  );
}

/// Reusable app lists section inside [PickTargetScreen].
class AppListsSection extends StatelessWidget {
  const AppListsSection({
    super.key,
    required this.appLists,
    required this.selectedIds,
    required this.onToggle,
    this.installed = const [],
    this.categories = const {},
    this.onManage,
  });

  final List<AppListDefinition> appLists;
  final Set<String> selectedIds;
  final ValueChanged<String> onToggle;
  final List<RuleTarget> installed;
  final Map<String, List<String>> categories;
  final VoidCallback? onManage;

  String _summary(AppListDefinition list) {
    final counted = installed.isEmpty
        ? null
        : matchedCount(list, installed, categories);
    final summary = appListSummary(list, matched: counted);
    if (list.description.isEmpty) return summary;
    return '${list.description} ($summary)';
  }

  @override
  Widget build(BuildContext context) {
    if (appLists.isEmpty && onManage == null) return const SizedBox.shrink();
    final pickedCount = appLists
        .where((item) => selectedIds.contains(item.id))
        .length;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        const SizedBox(height: 16),
        SectionLabel(text: 'App lists', trailing: '$pickedCount picked'),
        if (appLists.isNotEmpty)
          LockinGroup(
            children: [
              for (final list in appLists)
                GroupRow(
                  icon: targetIconFor(
                    kind: 'app_list',
                    id: list.id,
                    title: list.title,
                  ),
                  tone: selectedIds.contains(list.id)
                      ? LockinTone.accent
                      : LockinTone.neutral,
                  title: list.title.isEmpty ? list.id : list.title,
                  subtitle: _summary(list),
                  trailing: LockinCheckbox(
                    checked: selectedIds.contains(list.id),
                  ),
                  onTap: () => onToggle(list.id),
                ),
            ],
          ),
        if (onManage != null) ...[
          const SizedBox(height: 10),
          SizedBox(
            width: double.infinity,
            child: LockinButton(
              label: 'Manage app lists',
              kind: LockinButtonKind.secondary,
              icon: Icons.tune_rounded,
              onPressed: onManage,
            ),
          ),
        ],
      ],
    );
  }
}
