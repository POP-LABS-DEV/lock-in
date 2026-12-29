import 'dart:convert';

import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lockin/rules/review_page.dart';
import 'package:lockin/rules/site_favicon_cache.dart';
import 'package:lockin_ui/lockin_ui.dart';
// ignore: implementation_imports
import 'package:lockin_ui/src/pages/rules/review/app_usage_sheet.dart';

final _samplePng = base64Decode(
  'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==',
);

void main() {
  testWidgets(
    'a week shows hero metrics, fires, grants, why, apps, and suggestions',
    (tester) async {
      await tester.pumpWidget(
        MaterialApp(
          theme: LockinTheme.dark(),
          home: ReviewScreen(week: _filled, onSuggestion: (_) {}),
        ),
      );
      await tester.pump();

      expect(find.text('Daily Screen Time'), findsOneWidget);
      expect(find.text('24-Hour Rhythm'), findsOneWidget);
      expect(find.text('By Category'), findsOneWidget);
      expect(find.text('Top Apps'), findsOneWidget);
      expect(find.text('Top Websites'), findsOneWidget);
      expect(find.text('Review & add'), findsOneWidget);
      expect(find.text('Reddit'), findsWidgets);
      expect(find.text('2 blocks, 1 friction'), findsOneWidget);
      expect(find.text('a night pass'), findsOneWidget);
      expect(find.text('tired'), findsOneWidget);
      expect(find.text('YouTube'), findsWidgets);
      expect(find.text('news.ycombinator.com'), findsOneWidget);
    },
  );

  testWidgets(
    'tapping a day chip switches scope to that day and back to week',
    (tester) async {
      await tester.pumpWidget(
        MaterialApp(
          theme: LockinTheme.dark(),
          home: const ReviewScreen(week: _filled),
        ),
      );
      await tester.pump();

      await tester.tap(find.text('Mon'));
      await tester.pump();

      expect(find.text('Monday Rhythm'), findsOneWidget);
      expect(find.text('Monday Apps'), findsOneWidget);
      await tester.ensureVisible(find.text('example.com', skipOffstage: false));
      expect(find.text('example.com'), findsOneWidget);

      final week = find.text('Week');
      await tester.ensureVisible(week);
      await tester.tap(week);
      await tester.pump();

      expect(find.text('24-Hour Rhythm'), findsOneWidget);
      expect(find.text('Top Apps'), findsOneWidget);
    },
  );

  testWidgets(
    'tapping an app opens detail sheet and create rule callback fires',
    (tester) async {
      AppUsageEntry? created;
      await tester.pumpWidget(
        MaterialApp(
          theme: LockinTheme.dark(),
          home: ReviewScreen(
            week: _filled,
            onCreateRuleForApp: (app) => created = app,
          ),
        ),
      );
      await tester.pump();

      final youtubeTile = find.byType(RankedAppRow).first;
      await tester.ensureVisible(youtubeTile);
      await tester.tap(youtubeTile);
      await tester.pump();

      expect(find.text('7-Day Trend'), findsOneWidget);
      expect(find.text('Add limit for YouTube'), findsOneWidget);

      await tester.tap(find.text('Add limit for YouTube'));
      await tester.pump();

      expect(created?.appId, 'com.google.android.youtube');
    },
  );

  testWidgets('a website row asks for a site limit', (tester) async {
    SiteUsageEntry? selected;
    await tester.pumpWidget(
      MaterialApp(
        theme: LockinTheme.dark(),
        home: ReviewScreen(
          week: _filled,
          onCreateRuleForSite: (site) => selected = site,
        ),
      ),
    );
    await tester.pump();

    final site = find.text('news.ycombinator.com');
    await tester.ensureVisible(site);
    await tester.tap(site);
    await tester.pump();
    expect(selected?.host, 'news.ycombinator.com');
    expect(find.byIcon(Icons.chevron_right_rounded), findsWidgets);
  });

  test('limit titles and minutes stay descriptive and bounded', () {
    expect(
      descriptiveLimitTitle(current: 'zen for 315 minutes', appName: 'Zen'),
      'Daily limit · Zen',
    );
    expect(
      descriptiveLimitTitle(
        current: 'Daily limit · YouTube',
        appName: 'YouTube',
      ),
      'Daily limit · YouTube',
    );
    expect(suggestedDailyLimitMinutes(0), 30);
    expect(suggestedDailyLimitMinutes(40 * 60000), 30);
    expect(suggestedDailyLimitMinutes(10 * 60000), 15);
    expect(suggestedDailyLimitMinutes(400 * 60000), 180);
  });

  test('websites alone count as review rows', () {
    expect(
      const ReviewWeek(
        sites: [SiteUsageEntry(host: 'news.ycombinator.com', foregroundMs: 1)],
      ).hasRows,
      isTrue,
    );
  });

  testWidgets('usage access off shows warning banner and enable button', (
    tester,
  ) async {
    var tapped = false;
    await tester.pumpWidget(
      MaterialApp(
        theme: LockinTheme.dark(),
        home: ReviewScreen(
          week: const ReviewWeek(usageAccess: false),
          onUsageAccess: () => tapped = true,
        ),
      ),
    );
    await tester.pump();

    expect(
      find.text('Usage access is off, so app time is not counted.'),
      findsOneWidget,
    );
    expect(find.text('Enable Usage Access'), findsOneWidget);
    await tester.tap(find.text('Enable Usage Access'));
    await tester.pump();
    expect(tapped, isTrue);
    expect(find.text('Daily Screen Time'), findsNothing);
  });

  testWidgets(
    'app usage sheet closes cleanly via Close button, scrim, back, Escape, day switch, and week update',
    (tester) async {
      await tester.pumpWidget(
        MaterialApp(
          theme: LockinTheme.dark(),
          home: const ReviewScreen(week: _filled),
        ),
      );
      await tester.pump();

      // Open YouTube sheet and dismiss via Close button.
      final ytRow = find.byKey(
        const ValueKey('app-row-com.google.android.youtube'),
      );
      await tester.ensureVisible(ytRow);
      await tester.tap(ytRow);
      await tester.pump();
      expect(find.byType(AppUsageSheet), findsOneWidget);
      expect(find.text('Add limit for YouTube'), findsNothing);
      await tester.tap(find.byKey(const ValueKey('app-usage-sheet-close')));
      await tester.pump();
      expect(find.byType(AppUsageSheet), findsNothing);
      // Both rows remain intact.
      expect(ytRow, findsOneWidget);
      expect(
        find.byKey(const ValueKey('app-row-com.reddit.frontpage')),
        findsOneWidget,
      );

      // Toggle sort to Opens (Reddit moves above YouTube) and open Reddit.
      final opensToggle = find.text('Opens');
      await tester.ensureVisible(opensToggle);
      await tester.drag(
        find.byType(SingleChildScrollView),
        const Offset(0, 120),
      );
      await tester.pump();
      await tester.tap(opensToggle);
      await tester.pump();
      final redditRow = find.byKey(
        const ValueKey('app-row-com.reddit.frontpage'),
      );
      expect(
        tester.getTopLeft(redditRow).dy,
        lessThan(tester.getTopLeft(ytRow).dy),
      );
      await tester.ensureVisible(redditRow);
      await tester.tap(redditRow);
      await tester.pump();
      expect(
        find.byKey(const ValueKey('app-usage-sheet-com.reddit.frontpage')),
        findsOneWidget,
      );
      // System back pops the sheet, not ReviewScreen.
      await tester.binding.handlePopRoute();
      await tester.pump();
      expect(find.byType(AppUsageSheet), findsNothing);
      expect(find.byType(ReviewScreen), findsOneWidget);

      // Re-open Reddit and dismiss with Escape.
      await tester.tap(redditRow);
      await tester.pump();
      expect(find.byType(AppUsageSheet), findsOneWidget);
      await tester.sendKeyEvent(LogicalKeyboardKey.escape);
      await tester.pump();
      expect(find.byType(AppUsageSheet), findsNothing);

      // Re-open Reddit and dismiss by tapping the scrim.
      await tester.tap(redditRow);
      await tester.pump();
      expect(find.byType(AppUsageSheet), findsOneWidget);
      await tester.tapAt(const Offset(10, 10));
      await tester.pump();
      expect(find.byType(AppUsageSheet), findsNothing);

      // Switch to Monday, open YouTube, then rebuild week without YouTube -> auto-closes.
      final monChip = find.text('Mon');
      await tester.ensureVisible(monChip);
      await tester.drag(
        find.byType(SingleChildScrollView),
        const Offset(0, 120),
      );
      await tester.pump();
      await tester.tap(monChip);
      await tester.pump();
      final monYtRow = find.byKey(
        const ValueKey('app-row-com.google.android.youtube'),
      );
      await tester.ensureVisible(monYtRow);
      await tester.tap(monYtRow);
      await tester.pump();
      expect(find.byType(AppUsageSheet), findsOneWidget);

      await tester.pumpWidget(
        MaterialApp(
          theme: LockinTheme.dark(),
          home: const ReviewScreen(week: _withoutYoutube),
        ),
      );
      await tester.pump();
      expect(find.byType(AppUsageSheet), findsNothing);
    },
  );

  testWidgets(
    'Top Websites renders safe favicons and falls back to globe for missing or NSFW hosts',
    (tester) async {
      const sites = [
        SiteUsageEntry(host: 'github.com', foregroundMs: 25 * 60000, opens: 4),
        SiteUsageEntry(host: 'lobste.rs', foregroundMs: 12 * 60000, opens: 2),
        SiteUsageEntry(host: 'pornhub.com', foregroundMs: 5 * 60000, opens: 1),
        SiteUsageEntry(
          host: 'blocked.example',
          foregroundMs: 4 * 60000,
          opens: 1,
        ),
      ];
      await tester.pumpWidget(
        MaterialApp(
          theme: LockinTheme.dark(),
          home: ReviewScreen(
            week: const ReviewWeek(sites: sites),
            siteIcons: {
              'github.com': _samplePng,
              // Even if bytes were accidentally supplied, NSFW hosts must stay globe.
              'pornhub.com': _samplePng,
              'blocked.example': _samplePng,
            },
            nsfwHosts: const {'blocked.example'},
          ),
        ),
      );
      await tester.pump();

      final githubRow = find.byKey(const ValueKey('site-row-github.com'));
      final lobstersRow = find.byKey(const ValueKey('site-row-lobste.rs'));
      final adultRow = find.byKey(const ValueKey('site-row-pornhub.com'));
      final blockedRow = find.byKey(const ValueKey('site-row-blocked.example'));

      expect(
        find.descendant(of: githubRow, matching: find.byType(Image)),
        findsOneWidget,
      );
      expect(
        find.descendant(
          of: githubRow,
          matching: find.byIcon(Icons.public_rounded),
        ),
        findsNothing,
      );

      for (final fallbackRow in [lobstersRow, adultRow, blockedRow]) {
        expect(
          find.descendant(of: fallbackRow, matching: find.byType(Image)),
          findsNothing,
        );
        expect(
          find.descendant(
            of: fallbackRow,
            matching: find.byIcon(Icons.public_rounded),
          ),
          findsOneWidget,
        );
      }
    },
  );

  test('safe favicon cache never fetches suspected adult hosts', () async {
    var relayCalls = 0;
    var ddgCalls = 0;
    final cache = SiteFaviconCache(
      cacheDirProvider: () async => null,
      ddgFetcher: (_) async {
        ddgCalls++;
        return _samplePng;
      },
    );
    final res = await cache.resolveAll(
      const ['github.com', 'pornhub.com', 'native-adult.example'],
      isNsfwHost: (host) async => host == 'native-adult.example',
      fetchViaRelay: (host) async {
        relayCalls++;
        expect(host, 'github.com');
        return _samplePng;
      },
    );

    expect(relayCalls, 1);
    expect(ddgCalls, 0);
    expect(res.icons.containsKey('github.com'), isTrue);
    expect(res.icons.containsKey('pornhub.com'), isFalse);
    expect(res.icons.containsKey('native-adult.example'), isFalse);
    expect(res.nsfwHosts, containsAll(['pornhub.com', 'native-adult.example']));
  });
}

const _withoutYoutube = ReviewWeek(
  daily: [
    ReviewDay(
      shortLabel: 'Mon',
      fullLabel: 'Monday',
      foregroundMs: 52 * 60000,
      apps: [
        AppUsageEntry(
          appId: 'com.reddit.frontpage',
          name: 'Reddit',
          foregroundMs: 52 * 60000,
          opens: 24,
        ),
      ],
    ),
  ],
  apps: [
    AppUsageEntry(
      appId: 'com.reddit.frontpage',
      name: 'Reddit',
      foregroundMs: 52 * 60000,
      opens: 24,
    ),
  ],
);

const _filled = ReviewWeek(
  weeklyReview: true,
  reviewDay: 7,
  reviewMinute: 20 * 60,
  weekLabel: 'Nov 23 – 29',
  previousWeekMs: 5 * 3600000,
  nightWindows: [(22 * 60, 7 * 60)],
  daily: [
    ReviewDay(
      shortLabel: 'Mon',
      fullLabel: 'Monday',
      foregroundMs: 92 * 60000,
      lateNightMs: 22 * 60000,
      blocks: 2,
      grants: 1,
      hourlyMs: [
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        600000,
        900000,
        0,
        0,
        1200000,
        0,
        0,
        0,
        0,
        0,
        600000,
        900000,
        1320000,
        0,
        0,
        0,
      ],
      blockHours: [
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        2,
        0,
        0,
        0,
      ],
      apps: [
        AppUsageEntry(
          appId: 'com.google.android.youtube',
          name: 'YouTube',
          foregroundMs: 40 * 60000,
          opens: 6,
          category: 'Video',
        ),
      ],
      sites: [SiteUsageEntry(host: 'example.com', foregroundMs: 12 * 60000)],
    ),
    ReviewDay(
      shortLabel: 'Tue',
      fullLabel: 'Tuesday',
      foregroundMs: 120 * 60000,
    ),
  ],
  hours: [
    0,
    0,
    0,
    0,
    0,
    0,
    0,
    0,
    0,
    0,
    0,
    0,
    0,
    0,
    0,
    0,
    0,
    0,
    0,
    0,
    0,
    2700000,
    0,
    0,
  ],
  blockHours: [
    0,
    0,
    0,
    0,
    0,
    0,
    0,
    0,
    0,
    0,
    0,
    0,
    0,
    0,
    0,
    0,
    0,
    0,
    0,
    0,
    0,
    2,
    0,
    0,
  ],
  apps: [
    AppUsageEntry(
      appId: 'com.google.android.youtube',
      name: 'YouTube',
      foregroundMs: 140 * 60000,
      opens: 18,
      category: 'Video',
      dailyMs: [
        40 * 60000,
        30 * 60000,
        25 * 60000,
        20 * 60000,
        25 * 60000,
        0,
        0,
      ],
      hourlyMs: [
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        600000,
        0,
        0,
        0,
        0,
        0,
        900000,
        1200000,
        1800000,
        2700000,
        600000,
        0,
      ],
    ),
    AppUsageEntry(
      appId: 'com.reddit.frontpage',
      name: 'Reddit',
      foregroundMs: 52 * 60000,
      opens: 24,
      blocks: 2,
      category: 'Social',
      hasRule: true,
    ),
  ],
  categories: [
    CategoryShare(id: 'video', label: 'Video', foregroundMs: 140 * 60000),
    CategoryShare(id: 'social', label: 'Social', foregroundMs: 52 * 60000),
  ],
  sites: [
    SiteUsageEntry(
      host: 'news.ycombinator.com',
      foregroundMs: 28 * 60000,
      opens: 5,
    ),
  ],
  fires: [FireEntry(title: 'Reddit', blocks: 2, frictions: 1)],
  grants: [
    GrantEntry(reason: 'a night pass', when: 'Mon 9:10 pm', dayIndex: 0),
  ],
  why: ['tired'],
  suggestions: [
    SuggestionEntry(
      id: 'suggest:com.youtube',
      title: 'YouTube',
      detail: 'Open 40 minutes on that day.',
    ),
  ],
  reflection: 'Leave the phone in the kitchen.',
);
