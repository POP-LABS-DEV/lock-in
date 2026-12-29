import 'dart:io';
import 'dart:typed_data';

import 'package:fixnum/fixnum.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lockin/rules/review_model.dart';
import 'package:lockin/rules/review_page.dart';
import 'package:lockin_proto/lockin_proto.dart';

void main() {
  // Monday 2026-11-23 00:00:00 UTC -> epoch day 20780.
  final mondayUtc = DateTime.utc(2026, 11, 23);
  final wednesdayUtc = DateTime.utc(2026, 11, 25, 18, 0);
  const mondayEpoch = 20780;

  test('folds 14-day samples, icons, categories, hosts, blocks, and prior week', () {
    final ytIcon = Uint8List.fromList([1, 2, 3, 4]);
    final redditIcon = Uint8List.fromList([5, 6, 7, 8]);

    // Prior 7 days (Thursday Nov 12, 10:00 UTC — inside [Nov 12..18]): 60m YouTube.
    final priorSample = UsageSample(
      appId: 'com.google.android.youtube',
      startUnixMs: Int64(
        DateTime.utc(2026, 11, 17, 10, 0).millisecondsSinceEpoch,
      ),
      foregroundMs: Int64(60 * 60000),
      opens: 4,
    );

    // Current week Monday 21:30 UTC -> 45m YouTube (crosses 21 -> 22 hour boundary).
    final monYoutube = UsageSample(
      appId: 'com.google.android.youtube',
      startUnixMs: Int64(
        DateTime.utc(2026, 11, 23, 21, 30).millisecondsSinceEpoch,
      ),
      foregroundMs: Int64(45 * 60000),
      opens: 5,
    );

    // Current week Wednesday 14:00 UTC -> 20m Chrome on reddit.com.
    final wedBrowser = UsageSample(
      appId: 'com.android.chrome',
      host: 'reddit.com',
      startUnixMs: Int64(
        DateTime.utc(2026, 11, 25, 14, 0).millisecondsSinceEpoch,
      ),
      foregroundMs: Int64(20 * 60000),
      opens: 3,
    );

    final log = ActivityLog(
      samples: [priorSample, monYoutube, wedBrowser],
      blocks: [
        BlockRecord(
          id: 'b1',
          atUnixMs: Int64(
            DateTime.utc(2026, 11, 23, 21, 45).millisecondsSinceEpoch,
          ),
          flowId: 'flow_yt',
          decision: Decision.DECISION_BLOCK,
          appId: 'com.google.android.youtube',
        ),
      ],
      insights: Insights(
        days: [
          DailyRollup(
            epochDay: Int64(mondayEpoch),
            foregroundMs: Int64(45 * 60000),
            lateNightMs: Int64(15 * 60000),
            blocks: 1,
            grants: 1,
            topApps: [
              AppUsage(
                appId: 'com.google.android.youtube',
                displayName: 'YouTube',
                foregroundMs: Int64(45 * 60000),
                opens: 5,
              ),
            ],
          ),
          DailyRollup(
            epochDay: Int64(mondayEpoch + 2),
            foregroundMs: Int64(20 * 60000),
            topApps: [
              AppUsage(
                appId: 'com.android.chrome',
                displayName: 'Chrome',
                foregroundMs: Int64(20 * 60000),
                opens: 3,
              ),
            ],
          ),
        ],
        suggestions: [
          Suggestion(
            id: 'suggest:com.reddit.frontpage',
            title: 'Reddit',
            detail: 'Open 30 minutes on that day.',
          ),
        ],
      ),
      review: Review(
        weekStartUnixMs: Int64(mondayUtc.millisecondsSinceEpoch),
        fires: [
          FlowFires(
            flowId: 'flow_yt',
            title: 'YouTube Cap',
            blocks: 1,
            frictions: 2,
          ),
        ],
        grantReasons: [
          GrantReason(
            grantId: 'g1',
            reason: 'Late study',
            atUnixMs: Int64(
              DateTime.utc(2026, 11, 23, 22, 10).millisecondsSinceEpoch,
            ),
          ),
        ],
        whyAnswers: ['bored'],
        reflection: 'Charge outside bedroom.',
      ),
    );

    final bundle = PolicyBundle(
      flows: [
        Flow(
          id: 'flow_yt',
          title: 'YouTube Cap',
          enabled: true,
          selects: [
            SelectorRef(kind: 'app', key: 'com.google.android.youtube'),
          ],
        ),
      ],
      nightPlans: [
        NightPlan(enabled: true, lightsOutMinute: 22 * 60, wakeMinute: 7 * 60),
      ],
    );

    final week = buildReviewWeek(
      log: log,
      settings: LockinSettings(dayStartsMinute: 0),
      usageAccess: true,
      bundle: bundle,
      icons: {
        'com.google.android.youtube': ytIcon,
        'com.reddit.frontpage': redditIcon,
      },
      labels: {'com.google.android.youtube': 'YouTube'},
      categories: {
        'com.google.android.youtube': ['video'],
        'com.android.chrome': ['browser'],
      },
      now: wednesdayUtc,
      tzOffsetMinutes: 0,
    );

    // Rolling 7-day window ending Wednesday Nov 25 is Thu Nov 19 – Wed Nov 25.
    // No future days (Thu/Fri/Sat/Sun after Wed) appear in the chart.
    expect(week.weekLabel, 'Nov 19 – 25');
    expect(week.previousWeekMs, 60 * 60000);
    expect(week.totalForegroundMs, 65 * 60000);
    expect(week.totalLateNightMs, 15 * 60000);
    expect(week.nightWindows, [(22 * 60, 7 * 60)]);

    // Rolling 7 days: [Thu, Fri, Sat, Sun, Mon, Tue, Wed(today)].
    expect(week.daily.length, 7);
    expect(
      [for (final d in week.daily) d.shortLabel],
      ['Thu', 'Fri', 'Sat', 'Sun', 'Mon', 'Tue', 'Wed'],
    );
    expect(week.daily.last.isToday, isTrue);
    expect(week.daily.where((d) => d.isToday).length, 1);
    // Monday Nov 23 is index 4, split across hour 21 (30m) and hour 22 (15m).
    expect(week.daily[4].hourlyMs[21], 30 * 60000);
    expect(week.daily[4].hourlyMs[22], 15 * 60000);
    expect(week.daily[4].blockHours[21], 1);
    expect(week.daily[6].isToday, isTrue);

    // Top apps have real icon bytes, opens, blocks, and active rule badge.
    expect(week.apps.first.appId, 'com.google.android.youtube');
    expect(week.apps.first.image, ytIcon);
    expect(week.apps.first.opens, 5);
    expect(week.apps.first.blocks, 1);
    expect(week.apps.first.hasRule, isTrue);

    // Websites extracted from browser sample host.
    expect(week.sites.length, 1);
    expect(week.sites.first.host, 'reddit.com');
    expect(week.sites.first.foregroundMs, 20 * 60000);
    expect(week.daily[6].sites.single.host, 'reddit.com');
    expect(week.daily[6].sites.single.foregroundMs, 20 * 60000);
    expect(week.daily[4].sites, isEmpty);

    // Categories folded from app profiles.
    expect(week.categories.length, 2);

    // Fires and suggestions attach launcher icons.
    expect(week.fires.first.image, ytIcon);
    expect(week.suggestions.first.image, redditIcon);
  });

  test('buildUsageSnapshot computes today, 7-day series, and top 3 apps', () {
    final ytIcon = Uint8List.fromList([9, 9]);
    final log = ActivityLog(
      insights: Insights(
        days: [
          DailyRollup(
            epochDay: Int64(mondayEpoch),
            foregroundMs: Int64(90 * 60000),
          ),
          DailyRollup(
            epochDay: Int64(mondayEpoch + 2),
            foregroundMs: Int64(40 * 60000),
            blocks: 3,
            topApps: [
              AppUsage(
                appId: 'com.google.android.youtube',
                displayName: 'YouTube',
                foregroundMs: Int64(25 * 60000),
              ),
              AppUsage(
                appId: 'com.reddit.frontpage',
                displayName: 'Reddit',
                foregroundMs: Int64(15 * 60000),
              ),
            ],
          ),
        ],
      ),
    );

    final snap = buildUsageSnapshot(
      log: log,
      settings: LockinSettings(dayStartsMinute: 0),
      usageAccess: true,
      icons: {'com.google.android.youtube': ytIcon},
      now: wednesdayUtc,
      tzOffsetMinutes: 0,
    );

    expect(snap.todayMs, 40 * 60000);
    expect(snap.weekMs, 130 * 60000);
    expect(snap.blocksToday, 3);
    expect(snap.dailySeries.length, 7);
    expect(snap.dailySeries.last, 40.0);
    expect(snap.topApps.length, 2);
    expect(snap.topApps.first.image, ytIcon);
  });

  test('drops System UI and adds the other device once', () {
    final zenIcon = Uint8List.fromList([9]);
    final at = DateTime.utc(2026, 11, 25, 18);
    final log = ActivityLog(
      samples: [
        UsageSample(
          appId: 'com.android.systemui',
          startUnixMs: Int64(
            DateTime.utc(2026, 11, 25, 12).millisecondsSinceEpoch,
          ),
          foregroundMs: Int64(2 * 60 * 60000),
          opens: 40,
        ),
        UsageSample(
          appId: 'com.google.android.youtube',
          startUnixMs: Int64(
            DateTime.utc(2026, 11, 25, 15).millisecondsSinceEpoch,
          ),
          foregroundMs: Int64(10 * 60000),
          opens: 2,
        ),
      ],
      insights: Insights(
        days: [
          DailyRollup(
            epochDay: Int64(mondayEpoch + 2),
            foregroundMs: Int64(130 * 60000),
            topApps: [
              AppUsage(
                appId: 'com.android.systemui',
                displayName: 'System UI',
                foregroundMs: Int64(120 * 60000),
              ),
              AppUsage(
                appId: 'com.google.android.youtube',
                displayName: 'YouTube',
                foregroundMs: Int64(10 * 60000),
                opens: 2,
              ),
            ],
          ),
        ],
      ),
    );
    final week = buildReviewWeek(
      log: log,
      settings: LockinSettings(),
      usageAccess: true,
      labels: const {'zen': 'Zen'},
      icons: {'zen': zenIcon},
      now: at,
      tzOffsetMinutes: 0,
      selfDeviceId: 'phone',
      otherUsage: [
        SyncedDayUsage(
          usageDay: '2026-11-25',
          byDevice: [
            MapEntry(
              'phone',
              DeviceUsageContribution(
                deviceId: 'phone',
                counters: [
                  UsageCounter(
                    selector: SelectorRef(
                      kind: 'app',
                      key: 'com.google.android.youtube',
                    ),
                    foregroundMsDay: Int64(10 * 60000),
                  ),
                ],
              ),
            ),
            MapEntry(
              'cap',
              DeviceUsageContribution(
                deviceId: 'cap',
                updatedAtUnixMs: Int64(at.millisecondsSinceEpoch),
                counters: [
                  UsageCounter(
                    selector: SelectorRef(kind: 'app', key: 'zen'),
                    foregroundMsDay: Int64(30 * 60000),
                    opensDay: 1,
                    foregroundMsBuckets: [Int64(30 * 60000)],
                  ),
                ],
              ),
            ),
          ],
        ),
      ],
    );

    expect(
      week.apps.map((app) => app.appId),
      isNot(contains('com.android.systemui')),
    );
    final today = week.daily.last;
    expect(today.foregroundMs, 40 * 60000);
    final youtube = today.apps.firstWhere(
      (app) => app.appId == 'com.google.android.youtube',
    );
    expect(youtube.foregroundMs, 10 * 60000);
    final zen = today.apps.firstWhere((app) => app.appId == 'zen');
    expect(zen.name, 'Zen');
    expect(zen.foregroundMs, 30 * 60000);
    expect(zen.image, zenIcon);
    expect(today.hourlyMs[18], 30 * 60000);

    final snap = buildUsageSnapshot(
      log: log,
      settings: LockinSettings(),
      usageAccess: true,
      labels: const {'zen': 'Zen'},
      icons: {'zen': zenIcon},
      now: at,
      tzOffsetMinutes: 0,
      selfDeviceId: 'phone',
      otherUsage: [
        SyncedDayUsage(
          usageDay: '2026-11-25',
          byDevice: [
            MapEntry(
              'cap',
              DeviceUsageContribution(
                deviceId: 'cap',
                counters: [
                  UsageCounter(
                    selector: SelectorRef(kind: 'app', key: 'zen'),
                    foregroundMsDay: Int64(30 * 60000),
                  ),
                ],
              ),
            ),
          ],
        ),
      ],
    );
    expect(snap.todayMs, 40 * 60000);
    expect(snap.topApps.map((app) => app.name), isNot(contains('System UI')));
    expect(snap.topApps.map((app) => app.name), contains('Zen'));
  });

  test('host samples fill sites without inflating screen or browser time', () {
    const minutes = 30;
    final at = DateTime.utc(2026, 11, 25, 14, 0);
    UsageSample row({required String host, required int opens}) {
      return UsageSample(
        appId: 'zen',
        host: host,
        startUnixMs: Int64(at.millisecondsSinceEpoch),
        foregroundMs: Int64(minutes * 60000),
        opens: opens,
      );
    }

    final week = buildReviewWeek(
      log: ActivityLog(
        samples: [
          row(host: '', opens: 2),
          row(host: 'youtube.com', opens: 9),
        ],
      ),
      settings: LockinSettings(dayStartsMinute: 0),
      usageAccess: true,
      labels: {'zen': 'Zen'},
      now: DateTime.utc(2026, 11, 25, 18, 0),
      tzOffsetMinutes: 0,
    );

    expect(week.sites.single.host, 'youtube.com');
    expect(week.sites.single.foregroundMs, minutes * 60000);
    expect(week.totalForegroundMs, minutes * 60000);
    expect(week.previousWeekMs, 0);
    expect(week.hours[14], minutes * 60000);
    expect(week.hours.fold<int>(0, (sum, ms) => sum + ms), minutes * 60000);

    final zen = week.apps.single;
    expect(zen.appId, 'zen');
    expect(zen.name, 'Zen');
    expect(zen.foregroundMs, minutes * 60000);
    expect(zen.opens, 2);

    final today = week.daily.last;
    expect(today.foregroundMs, minutes * 60000);
    expect(today.hourlyMs[14], minutes * 60000);
    expect(today.hourlyMs.fold<int>(0, (sum, ms) => sum + ms), minutes * 60000);
    expect(today.sites.single.host, 'youtube.com');
    expect(today.sites.single.foregroundMs, minutes * 60000);
    expect(today.apps.single.foregroundMs, minutes * 60000);
  });

  test('desktop path loads synced-day-usage.pb, adds phone apps, and avoids doubling desktop', () async {
    final tempDir = await Directory.systemTemp.createTemp('lockin_review_');
    addTearDown(() => tempDir.delete(recursive: true));

    final at = DateTime.utc(2026, 12, 23, 18, 0);
    final phoneIcon = Uint8List.fromList([7, 7, 7]);
    final syncedDay = SyncedDayUsage(
      usageDay: '2026-12-23',
      byDevice: [
        MapEntry(
          'cap-desktop',
          DeviceUsageContribution(
            deviceId: 'cap-desktop',
            updatedAtUnixMs: Int64(at.millisecondsSinceEpoch),
            counters: [
              UsageCounter(
                selector: SelectorRef(kind: 'app', key: 'zen'),
                foregroundMsDay: Int64(45 * 60000),
                opensDay: 9,
              ),
            ],
          ),
        ),
        MapEntry(
          'pixel-phone',
          DeviceUsageContribution(
            deviceId: 'pixel-phone',
            updatedAtUnixMs: Int64(at.millisecondsSinceEpoch),
            counters: [
              UsageCounter(
                selector: SelectorRef(kind: 'app', key: 'org.mozilla.fenix'),
                foregroundMsDay: Int64(18 * 60000),
                opensDay: 4,
                foregroundMsBuckets: [Int64(18 * 60000)],
              ),
              UsageCounter(
                selector: SelectorRef(kind: 'app', key: 'com.whatsapp'),
                foregroundMsDay: Int64(7 * 60000),
                opensDay: 6,
              ),
              UsageCounter(
                selector: SelectorRef(kind: 'app', key: 'com.discord'),
                foregroundMsDay: Int64(0),
                opensDay: 0,
              ),
            ],
          ),
        ),
      ],
    );
    await File('${tempDir.path}/synced-day-usage.pb')
        .writeAsBytes(syncedDay.writeToBuffer());

    final synced = await loadDesktopSyncedUsage(
      stateDir: tempDir.path,
      selfDeviceIdLoader: () async => 'cap-desktop',
    );
    expect(synced.selfDeviceId, 'cap-desktop');
    expect(synced.days.length, 1);

    final desktopLog = ActivityLog(
      samples: [
        UsageSample(
          appId: 'zen',
          startUnixMs: Int64(
            DateTime.utc(2026, 12, 23, 14, 0).millisecondsSinceEpoch,
          ),
          foregroundMs: Int64(45 * 60000),
          opens: 9,
        ),
      ],
    );

    final week = buildReviewWeek(
      log: desktopLog,
      settings: LockinSettings(dayStartsMinute: 0),
      usageAccess: true,
      icons: {'org.mozilla.fenix': phoneIcon},
      labels: const {
        'zen': 'Zen Browser',
        'org.mozilla.fenix': 'Firefox',
        'com.whatsapp': 'WhatsApp',
      },
      otherUsage: synced.days,
      selfDeviceId: synced.selfDeviceId,
      now: at,
      tzOffsetMinutes: 0,
    );

    final zen = week.apps.firstWhere((app) => app.appId == 'zen');
    expect(zen.foregroundMs, 45 * 60000);
    expect(zen.opens, 9);

    final firefox = week.apps.firstWhere(
      (app) => app.appId == 'org.mozilla.fenix',
    );
    expect(firefox.name, 'Firefox');
    expect(firefox.foregroundMs, 18 * 60000);
    expect(firefox.opens, 4);
    expect(firefox.image, phoneIcon);

    final whatsapp = week.apps.firstWhere((app) => app.appId == 'com.whatsapp');
    expect(whatsapp.name, 'WhatsApp');
    expect(whatsapp.foregroundMs, 7 * 60000);
    expect(whatsapp.opens, 6);

    expect(week.apps.map((a) => a.appId), isNot(contains('com.discord')));
    expect(week.daily.last.foregroundMs, (45 + 18 + 7) * 60000);
    expect(week.daily.last.hourlyMs[18], 18 * 60000);

    // Without a known self device id, desktop skips remote usage instead of doubling.
    final safeEmpty = await loadDesktopSyncedUsage(
      stateDir: tempDir.path,
      selfDeviceIdLoader: () async => '',
    );
    final safeWeek = buildReviewWeek(
      log: desktopLog,
      settings: LockinSettings(dayStartsMinute: 0),
      usageAccess: true,
      otherUsage: safeEmpty.days,
      selfDeviceId: safeEmpty.selfDeviceId,
      now: at,
      tzOffsetMinutes: 0,
    );
    expect(safeWeek.daily.last.foregroundMs, 45 * 60000);
  });
}
