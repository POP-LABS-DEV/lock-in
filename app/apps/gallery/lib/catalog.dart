import 'package:flutter/material.dart';
import 'package:lockin_ui/lockin_ui.dart';
import 'package:widgetbook/widgetbook.dart';

import 'slides/health_deck.dart';
import 'slides/rule_assistant_slide.dart';

void main() {
  runApp(const ComponentCatalog());
}

class ComponentCatalog extends StatelessWidget {
  const ComponentCatalog({super.key});

  @override
  Widget build(BuildContext context) {
    return Widgetbook.material(
      addons: [
        MaterialThemeAddon(
          themes: [
            WidgetbookTheme(name: 'Dark', data: LockinTheme.dark()),
            WidgetbookTheme(name: 'Light', data: LockinTheme.light()),
          ],
        ),
        ViewportAddon([Viewports.none, AndroidViewports.samsungGalaxyA50]),
      ],
      directories: [
        WidgetbookComponent(
          name: 'RulesHomeScreen',
          useCases: [
            WidgetbookUseCase(
              name: 'Rules',
              builder: (context) => const RulesHomeScreen(),
            ),
          ],
        ),
        WidgetbookComponent(
          name: 'RuleAssistantPanel',
          useCases: [
            WidgetbookUseCase(
              name: 'Phone · Start a Conversation',
              builder: (_) => buildRuleAssistantPhone(),
            ),
            WidgetbookUseCase(
              name: 'Desktop · Review a Proposal',
              builder: (_) => buildRuleAssistantDesktop(),
            ),
          ],
        ),
        WidgetbookComponent(
          name: 'PhoneOwnerScreen',
          useCases: [
            WidgetbookUseCase(
              name: 'Phone ready',
              builder: (context) => PhoneOwnerScreen(
                onBack: () {},
                status: 'This phone is ready.',
                statusOk: true,
                phones: const [
                  PhoneOwnerChoice(
                    serial: 'TESTSERIAL0001',
                    label: 'Pixel 8 Pro',
                    stateLabel: 'Ready',
                    selected: true,
                    ready: true,
                  ),
                ],
                checks: const [
                  PhoneOwnerCheck(
                    title: 'USB debugging',
                    detail: 'This computer is allowed.',
                    ok: true,
                  ),
                  PhoneOwnerCheck(
                    title: 'Lock-In',
                    detail: 'The production app is on the phone.',
                    ok: true,
                  ),
                  PhoneOwnerCheck(
                    title: 'Accounts',
                    detail: 'No accounts on the phone.',
                    ok: true,
                  ),
                ],
                buttonLabel: 'Set device owner',
                onSetOwner: () {},
                onRefresh: () {},
              ),
            ),
          ],
        ),
        WidgetbookComponent(
          name: 'SettingsHomeScreen',
          useCases: [
            WidgetbookUseCase(
              name: 'Settings',
              builder: (context) => const SettingsHomeScreen(),
            ),
          ],
        ),
        WidgetbookComponent(
          name: 'RuleCard',
          useCases: [
            WidgetbookUseCase(
              name: 'With a meter',
              builder: (context) => const Padding(
                padding: EdgeInsets.all(20),
                child: RuleCard(
                  tag: 'Restricted',
                  title: 'Reddit is allowed 20 minutes a day.',
                  enabled: true,
                  meter: 0.4,
                  meterLabel: '8 minutes used',
                  meterTrailing: '12 minutes left',
                  details: [
                    RuleDetail(
                      icon: Icons.timelapse,
                      text: 'Resets at midnight',
                    ),
                  ],
                ),
              ),
            ),
          ],
        ),
        WidgetbookComponent(
          name: 'BlockCard',
          useCases: [
            WidgetbookUseCase(
              name: 'App blocked with end time',
              builder: (context) => const Padding(
                padding: EdgeInsets.all(20),
                child: BlockCard(
                  title: 'Instagram is blocked',
                  explanation: 'Focus block until the assignment is in.',
                  until: '17:00',
                ),
              ),
            ),
          ],
        ),
        WidgetbookComponent(
          name: 'ExtensionsScreen',
          useCases: [
            WidgetbookUseCase(
              name: 'Installed and catalog',
              builder: (context) => ExtensionsScreen(
                installed: const [
                  ExtensionRow(
                    id: 'lock-in.extension.driving',
                    name: 'Driving',
                    version: '1',
                    origin: 'Yours',
                    classLabel: 'App',
                    description: 'Speed and posted-limit hold times from GPS. A rule decides what these facts do.',
                    removable: true,
                    signalNames: ['Speed', 'Posted limit', 'Trip active'],
                    hasSettings: true,
                  ),
                  ExtensionRow(
                    id: 'lockin.user.browser.firefox',
                    name: 'Firefox',
                    version: '1',
                    origin: 'Yours',
                    classLabel: 'Browser',
                    description: 'Pages in Firefox. Reads the address bar.',
                    removable: true,
                    walkOn: true,
                    packageCount: 23,
                    hasSettings: true,
                  ),
                  ExtensionRow(
                    id: 'lock-in.extension.list.ads',
                    name: 'Ads',
                    version: '1',
                    origin: 'Yours',
                    classLabel: 'Site list',
                    description: 'Ad servers.',
                    removable: true,
                  ),
                ],
                available: const [
                  ExtensionRow(
                    id: 'lock-in.extension.vision.adult',
                    name: 'Adult screen check',
                    version: '1',
                    origin: 'Yours',
                    classLabel: 'App',
                    description: 'On-device check of what is on screen. One precision at a time.',
                  ),
                  ExtensionRow(
                    id: 'lock-in.extension.list.basic',
                    name: 'Basic',
                    version: '1',
                    origin: 'Yours',
                    classLabel: 'Site list',
                    description: 'Starter protection list.',
                  ),
                ],
                onInstall: (_) {},
                onAskRemove: (_) {},
                onWalk: (_) {},
                onOpenSettings: (_) {},
              ),
            ),
          ],
        ),
        WidgetbookComponent(
          name: 'LockinSegmentedBar',
          useCases: [
            WidgetbookUseCase(
              name: 'Two tabs with counts',
              builder: (context) => const Padding(
                padding: EdgeInsets.all(20),
                child: LockinSegmentedBar(
                  selectedId: 'installed',
                  tabs: [
                    SegmentTab(id: 'installed', label: 'Installed', count: 4),
                    SegmentTab(id: 'browse', label: 'Browse', count: 38),
                  ],
                ),
              ),
            ),
          ],
        ),
        WidgetbookComponent(
          name: 'LockinEmptyState',
          useCases: [
            WidgetbookUseCase(
              name: 'With CTA',
              builder: (context) => const Padding(
                padding: EdgeInsets.all(20),
                child: LockinEmptyState(
                  icon: Icons.extension_outlined,
                  title: 'No Extensions Installed',
                  body: 'Add companions, browser checks, or site lists.',
                  actionLabel: 'Browse Catalog',
                  actionIcon: Icons.explore_outlined,
                  onAction: _noop,
                ),
              ),
            ),
          ],
        ),
        WidgetbookComponent(
          name: 'CalendarSection',
          useCases: [
            WidgetbookUseCase(
              name: 'Gap and blank day',
              builder: (context) => const CalendarSection(
                gapMinutes: 30,
                unloggedMinutes: 60,
                failClosed: true,
                onGapMinutesChanged: _unused,
                onUnloggedMinutesChanged: _unused,
                onFailClosedChanged: _unused,
                onOpenSettings: _noop,
              ),
            ),
          ],
        ),
        WidgetbookComponent(
          name: 'CalendarSettingsScreen',
          useCases: [
            WidgetbookUseCase(
              name: 'Actuals and buckets',
              builder: (context) => CalendarSettingsScreen(
                onBack: _noop,
                initial: const CalendarSettings(
                  actualsCalendarId: 'actuals',
                  planCalendarId: 'plan',
                  dayStartMinute: 8 * 60,
                  graceMinutes: 30,
                  minBlockMinutes: 15,
                  bucketApps: {
                    'Work': {'com.android.chrome'},
                    'Entertainment': {'com.google.android.youtube'},
                  },
                ),
                calendars: const [
                  CalendarAccount(id: 'actuals', name: 'Actuals'),
                  CalendarAccount(id: 'plan', name: 'Plan', writable: false),
                ],
                apps: const [
                  CalendarAppChoice(
                    packageId: 'com.android.chrome',
                    label: 'Chrome',
                    icon: Icons.public_outlined,
                  ),
                  CalendarAppChoice(
                    packageId: 'com.google.android.youtube',
                    label: 'YouTube',
                    icon: Icons.play_circle_outline,
                  ),
                ],
              ),
            ),
          ],
        ),
        WidgetbookComponent(
          name: 'CalendarQuickLogScreen',
          useCases: [
            WidgetbookUseCase(
              name: 'Gaps and actuals',
              builder: (context) => CalendarQuickLogScreen(
                onBack: _noop,
                gaps: const [
                  CalendarGap(
                    startMs: 0,
                    endMs: 90 * 60 * 1000,
                    label: '1:15 PM to 2:45 PM (1h 30m)',
                    planTitle: 'ECE 351 lab',
                  ),
                ],
                entries: const [
                  CalendarActual(
                    eventId: 'work-1',
                    label: '9:00 AM to 11:00 AM (2h)',
                    title: 'Work',
                    note: 'Lock-In calendar spec',
                  ),
                ],
              ),
            ),
          ],
        ),
        WidgetbookComponent(
          name: 'HealthConnectSection',
          useCases: [
            WidgetbookUseCase(
              name: 'Calorie ranges',
              builder: (context) => const HealthConnectSection(
                checks: [
                  CalorieRangeCheck(
                    metric: 'nutrition',
                    windowDays: 1,
                    maxKcal: 2000,
                  ),
                ],
                maxDaysSinceWorkout: 3,
                failClosed: false,
                onChecksChanged: _unused,
                onMaxDaysChanged: _unused,
                onFailClosedChanged: _unused,
              ),
            ),
          ],
        ),
        WidgetbookComponent(
          name: 'WearableSection',
          useCases: [
            WidgetbookUseCase(
              name: 'Hourly heart rate',
              builder: (context) => WearableSection(
                windowMinutes: 60,
                minBpm: 120,
                failClosed: true,
                onWindowMinutesChanged: _unused,
                onMinBpmChanged: _unused,
                onFailClosedChanged: _unused,
              ),
            ),
          ],
        ),
        WidgetbookComponent(
          name: 'DrivingSection',
          useCases: [
            WidgetbookUseCase(
              name: 'Warn and punish holds',
              builder: (context) => DrivingSection(
                warnHoldS: 8,
                punishHoldS: 20,
                useCap: true,
                useLimit: true,
                failClosed: false,
                onWarnHoldChanged: _unused,
                onPunishHoldChanged: _unused,
                onUseCapChanged: _unused,
                onUseLimitChanged: _unused,
                onFailClosedChanged: _unused,
              ),
            ),
          ],
        ),
        WidgetbookComponent(
          name: 'LinkOpenScreen',
          useCases: [
            WidgetbookUseCase(
              name: 'Pick a browser',
              builder: (context) => LinkOpenScreen(
                url: 'https://www.youtube.com/watch?v=example',
                browsers: const [
                  LinkBrowserOption(
                    appId: 'org.mozilla.firefox',
                    name: 'Firefox',
                    privateFromOtherApps: true,
                  ),
                  LinkBrowserOption(
                    appId: 'com.android.chrome',
                    name: 'Chrome',
                    privateFromOtherApps: false,
                    privateNote: 'Chrome ignores private requests unless Chrome itself sent them.',
                  ),
                ],
                onOpen: (_, _) {},
              ),
            ),
          ],
        ),
        WidgetbookComponent(
          name: 'BatteryScreen',
          useCases: [
            WidgetbookUseCase(
              name: '24h overview',
              builder: (context) => BatteryScreen(
                view: sampleBatteryView,
                onBack: _noop,
                onWindowChanged: _unused,
                onOpenOptimizations: _noop,
                onOpenResource: _unused,
              ),
            ),
          ],
        ),
        WidgetbookComponent(
          name: 'OptimizationsScreen',
          useCases: [
            WidgetbookUseCase(
              name: 'Locked device recommendations',
              builder: (context) => OptimizationsScreen(
                items: sampleOptimizations,
                protectionOn: true,
                onBack: _noop,
                onToggleSafePref: (_, _) {},
                onOpenItem: _unused,
              ),
            ),
          ],
        ),
        WidgetbookComponent(
          name: 'TelemetryComponents',
          useCases: [
            WidgetbookUseCase(
              name: 'Hero, Chart, Bar, OptimizationCard',
              builder: (context) => LockinScaffold(
                title: 'Telemetry Kit',
                onBack: _noop,
                body: LockinList(
                  children: [
                    const MetricHeroCard(
                      eyebrow: 'Overall Lock-In Battery',
                      primaryValue: '4.2%',
                      secondaryValue: '182 mAh est.',
                      badge: 'Moderate',
                      tone: LockinTone.accent,
                      stats: [
                        HeroStat(label: 'CPU Time', value: '14m 20s'),
                        HeroStat(label: 'GPS / Wake', value: '8m GPS'),
                      ],
                    ),
                    LockinCard(
                      child: SparkAreaChart(
                        points: sampleBatteryView.timeline,
                        unit: 'mAh',
                      ),
                    ),
                    LockinCard(
                      child: StackedBreakdownBar(
                        slices: sampleBatteryView.slices,
                      ),
                    ),
                    ResourceBarRow(
                      icon: Icons.visibility_outlined,
                      title: 'Screen Watch',
                      subtitle: '7m 40s CPU · 94 mAh · 412 runs',
                      primaryMetric: '52%',
                      secondaryMetric: '7m 40s',
                      fraction: 0.85,
                      tone: LockinTone.danger,
                      onTap: _noop,
                    ),
                  ],
                ),
              ),
            ),
          ],
        ),
      ],
    );
  }
}

void _unused(Object? _) {}

void _noop() {}
