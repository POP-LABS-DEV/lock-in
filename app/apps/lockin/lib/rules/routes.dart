import 'package:go_router/go_router.dart';
import 'package:lockin_ui/lockin_ui.dart';

import '../rules_page.dart';
import 'active_blocks_page.dart';
import 'alarms_page.dart';
import 'app_list_edit_page.dart';
import 'app_lists_page.dart';
import 'classify_page.dart';
import 'defaults_page.dart';
import 'draft_page.dart';
import 'new_rule_hub_page.dart';
import 'night_page.dart';
import 'night_recovery.dart';
import 'place_edit_page.dart';
import 'places_page.dart';
import 'profile_edit_page.dart';
import 'profiles_page.dart';
import 'review_page.dart';
import 'targets_page.dart';
import 'v2_edit_page.dart';

final rulesRoutes = <RouteBase>[
  GoRoute(
    path: '/',
    builder: (context, state) => const RulesPage(),
    routes: [
      GoRoute(
        path: 'rules/new',
        builder: (context, state) => const NewRuleHubPage(),
      ),
      GoRoute(
        path: 'edit',
        builder: (context, state) {
          final extra = state.extra;
          final mode = state.uri.queryParameters['mode'];
          return RuleEditV2Page(
            flowId: state.uri.queryParameters['id'],
            startAdvanced: mode == 'flow' || mode == 'code',
            startCode: mode == 'code',
            returnEdits: state.uri.queryParameters['hold'] == '1',
            initialBasic: extra is BasicRuleModel ? extra : null,
            initialFlow: extra is RuleFlowGraph ? extra : null,
            incomingDraft: extra is RuleDraft ? extra : null,
          );
        },
      ),
      GoRoute(
        path: 'rules/draft',
        builder: (context, state) => const DraftRulePage(),
      ),
      GoRoute(
        path: 'rules/classify',
        builder: (context, state) {
          final query = state.uri.queryParameters;
          return ClassifyHeldPage(
            appId: query['app'] ?? '',
            waiting: query['wait'] == '1',
          );
        },
      ),
      GoRoute(
        path: 'targets',
        builder: (context, state) => PickTargetsPage(
          initial: _targets(state.extra),
          localOnly: state.uri.queryParameters['device'] == 'local',
        ),
      ),
      GoRoute(
        path: 'rules/app-lists',
        builder: (context, state) => const AppListsPage(),
        routes: [
          GoRoute(
            path: 'edit',
            builder: (context, state) =>
                AppListEditPage(listId: state.uri.queryParameters['id']),
          ),
        ],
      ),
      GoRoute(
        path: 'rules/profiles',
        builder: (context, state) => const ProfilesPage(),
        routes: [
          GoRoute(
            path: 'edit',
            builder: (context, state) =>
                ProfileEditPage(profileId: state.uri.queryParameters['id']),
          ),
        ],
      ),
      GoRoute(
        path: 'rules/blocking',
        builder: (context, state) => const BlockingPage(),
      ),
      GoRoute(
        path: 'rules/review',
        builder: (context, state) => const ReviewPage(),
      ),
      GoRoute(
        path: 'rules/blocks',
        builder: (context, state) => const ActiveBlocksPage(),
      ),
      GoRoute(
        path: 'rules/night',
        builder: (context, state) => const NightPage(),
        routes: [
          GoRoute(
            path: 'allowed',
            builder: (context, state) =>
                AllowedNightPage(initial: _allowed(state.extra)),
          ),
          GoRoute(
            path: 'end',
            builder: (context, state) => const NightEndPage(),
          ),
        ],
      ),
      GoRoute(
        path: 'rules/alarms',
        builder: (context, state) => const AlarmsPage(),
        routes: [
          GoRoute(
            path: 'edit',
            builder: (context, state) =>
                AlarmEditPage(alarmId: state.uri.queryParameters['id']),
          ),
          GoRoute(
            path: 'disarm',
            builder: (context, state) =>
                AlarmDisarmPage(planId: state.uri.queryParameters['id'] ?? ''),
          ),
        ],
      ),
      GoRoute(
        path: 'rules/places',
        builder: (context, state) => const PlacesPage(),
        routes: [
          GoRoute(
            path: 'edit',
            builder: (context, state) =>
                PlaceEditPage(placeId: state.uri.queryParameters['id']),
          ),
        ],
      ),
    ],
  ),
];

List<RuleTarget> _targets(Object? extra) {
  if (extra is List<RuleTarget>) return extra;
  if (extra is! List) return const [];
  return [
    for (final item in extra)
      if (item is RuleTarget) item,
  ];
}

List<AllowedApp> _allowed(Object? extra) {
  if (extra is List<AllowedApp>) return extra;
  if (extra is! List) return const [];
  return [
    for (final item in extra)
      if (item is AllowedApp) item,
  ];
}
