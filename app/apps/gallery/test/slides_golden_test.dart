import 'dart:typed_data';

import 'package:alchemist/alchemist.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:gallery/deck.dart';
import 'package:gallery/gallery_chrome.dart';
import 'package:gallery/slides/night_slide.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

import 'golden_slide.dart';

/// 16 px blurple square standing in for a launcher icon carried from the desktop.
const _carriedDesktopIcon = <int>[
  137,
  80,
  78,
  71,
  13,
  10,
  26,
  10,
  0,
  0,
  0,
  13,
  73,
  72,
  68,
  82,
  0,
  0,
  0,
  16,
  0,
  0,
  0,
  16,
  8,
  2,
  0,
  0,
  0,
  144,
  145,
  104,
  54,
  0,
  0,
  0,
  22,
  73,
  68,
  65,
  84,
  120,
  218,
  99,
  136,
  72,
  253,
  68,
  18,
  98,
  24,
  213,
  48,
  170,
  97,
  248,
  106,
  0,
  0,
  135,
  173,
  175,
  16,
  76,
  104,
  117,
  122,
  0,
  0,
  0,
  0,
  73,
  69,
  78,
  68,
  174,
  66,
  96,
  130,
];

void main() {
  final nav = GalleryNav(onTab: (_) {}, onBack: () {});
  for (final page in deckPages) {
    slideGolden(page.golden, page.build(nav), height: page.height);
    if (page.light) {
      slideGolden(
        '${page.golden}_light',
        page.build(nav),
        height: page.height,
        light: true,
      );
    }
  }
  slideGolden(
    'alarm_editor_task',
    AlarmEditorScreen(
      onBack: nav.onBack,
      draft: const AlarmDraft(
        id: 'morning',
        title: 'Morning',
        intervalMinutes: 15,
        clauses: [
          AlarmClauseDraft(
            role: AlarmRole.ringWhen,
            kind: AlarmClauseKind.quotaReached,
            minutes: 30,
            targets: [
              RuleTarget(name: 'Instagram', package: 'com.instagram.android'),
            ],
          ),
          AlarmClauseDraft(
            role: AlarmRole.quietWhile,
            kind: AlarmClauseKind.appOpen,
            targets: [
              RuleTarget(name: 'TikTok', package: 'com.zhiliaoapp.musically'),
            ],
          ),
        ],
      ),
      profiles: const {'work': 'Work'},
      onPickApps: (_) async => null,
      onPreview: (_, _) async {},
      onStopPreview: () {},
    ),
    height: 1380,
  );
  slideGolden(
    'upstream_add',
    const ColoredBox(
      color: Color(0xFF111214),
      child: Align(
        alignment: Alignment.bottomCenter,
        child: UpstreamEditorSheet(isAdd: true),
      ),
    ),
    height: 1280,
  );
  slideGolden(
    'upstream_add_openvpn',
    const ColoredBox(
      color: Color(0xFF111214),
      child: Align(
        alignment: Alignment.bottomCenter,
        child: UpstreamEditorSheet(
          isAdd: true,
          initialConfig:
              'client\n'
              'dev tun\n'
              'proto udp\n'
              'remote vpn.example.com 1194\n',
        ),
      ),
    ),
    height: 1680,
  );
  slideGolden(
    'alarm_sound_sheet',
    AlarmSoundSheet(
      sounds: const [
        AlarmSoundChoice(
          uuid: '6f1e0c4a9b2d4e8fa1c3b5d7e9f0a2b4',
          name: 'Soft chime',
        ),
        AlarmSoundChoice(
          uuid: '1a2b3c4d5e6f708192a3b4c5d6e7f809',
          name: 'Morning bell',
        ),
      ],
      selected: '6f1e0c4a9b2d4e8fa1c3b5d7e9f0a2b4',
    ),
    height: 480,
  );
  slideGolden(
    'night_desktop_setup',
    NightSlide(nav: nav),
    width: 1120,
    height: 1860,
  );
  slideGolden(
    'night_desktop_recovery',
    AppLockScreen(
      ask: 'Confirm with your face or password.',
      nightLine: 'On until 7:00 AM',
      canEnd: true,
      onEnd: _noop,
      onUnlock: _noop,
    ),
    width: 1120,
    height: 720,
  );
  slideGolden(
    'night_editor_pickers',
    NightEditorScreen(
      onBack: nav.onBack,
      draft: const NightDraft(
        windDown: 0,
        passes: 3,
        passMinutes: 15,
        budgetMinutes: 60,
        deadMinutes: 15,
      ),
      onAllowed: (_) async => null,
    ),
    height: 1080,
  );
  slideGolden(
    'tmp_browsers_guide',
    BrowsersLinksScreen(
      choice: BrowserChoice.fixed,
      privateMode: PrivateMode.ask,
      readWebViews: true,
      requireExtension: true,
      firefoxExtensionMissing: true,
      browserAppId: 'org.mozilla.fenix',
      roleHeld: false,
      browsers: const [
        LinkBrowserOption(
          appId: 'org.mozilla.fenix',
          name: 'Firefox Nightly',
          privateFromOtherApps: true,
        ),
      ],
      onChoice: (_) {},
      onBrowser: (_) {},
      onPrivate: (_) {},
      onReadWebViews: (_) {},
      onRequireExtension: (_) {},
    ),
    height: 1200,
  );
  slideGolden('value_picker', const _ValuePickerSlide(), height: 560);
  slideGolden('clock_picker', const _ClockPickerSlide(), height: 760);
  slideGolden('disabled_row', const _DisabledRowSlide(), height: 620);
  slideGolden(
    'grouped_check_list',
    const _GroupedCheckListSlide(),
    height: 940,
  );
  slideGolden('app_row', const _AppRowSlide(), height: 620);
  slideGolden(
    'linux_desktop_settings',
    SettingsHomeScreen(
      onTab: nav.onTab,
      stats: const [
        StatusStat(label: 'Root daemon', value: 'On'),
        StatusStat(label: 'Active shields', value: '7 on', highlight: true),
      ],
      footerIcon: Icons.shield_outlined,
      footer: 'Lock-In daemon is guarding this computer',
      footerTrailing: 'Active',
      rows: [
        SettingsHomeRow(
          section: 'Protection',
          icon: Icons.lock_outline_rounded,
          title: 'Device Protection',
          subtitle: 'Lock-In guards itself',
          badge: 'On',
          onTap: () {},
        ),
        SettingsHomeRow(
          icon: Icons.monitor_heart_outlined,
          title: 'Protection Health',
          subtitle: 'Whether each block is running',
          onTap: () {},
        ),
        SettingsHomeRow(
          icon: Icons.checklist_rounded,
          title: 'Setup',
          subtitle: 'Root daemon, browsers, and network',
          onTap: () {},
        ),
        SettingsHomeRow(
          section: 'Network',
          icon: Icons.vpn_lock_outlined,
          title: 'VPN Upstreams',
          subtitle: 'VPN and site blocks',
          onTap: () {},
        ),
        SettingsHomeRow(
          icon: Icons.language_rounded,
          title: 'Browsers',
          subtitle: 'Managed browser policies and extension',
          onTap: () {},
        ),
        SettingsHomeRow(
          section: 'Account',
          icon: Icons.person_outline,
          title: 'Account',
          subtitle: 'This computer on the relay',
          onTap: () {},
        ),
        SettingsHomeRow(
          icon: Icons.devices_outlined,
          title: 'Other Devices',
          subtitle: 'Link a phone, sync, and pair by QR',
          onTap: () {},
        ),
      ],
    ),
    width: 1120,
    height: 920,
  );
  slideGolden(
    'linux_devices_reverse_qr',
    DevicesScreen(
      onBack: nav.onBack,
      thisComputer: true,
      accountId: '998ee2f2e65439f9',
      devices: const [
        LinkedDevice(
          deviceId: '2vgk66hpcbfxfsax',
          thisPhone: true,
          displayName: 'cappx13',
          computer: true,
        ),
        LinkedDevice(deviceId: 'fln7vcwny5xcmfk3', displayName: 'Pixel 11 Pro'),
      ],
      pairQrPayload: 'lockin://enroll?host=MTI3LjAuMC4xOjg3OTA&join=join_demo&ed=AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA&x=BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB&name=Y2FwcHgxMw',
      pairQrNote: 'Open Other Devices on your phone and scan this code.',
      onShowPairQr: () {},
      onShowCode: () {},
      onRemove: (_) {},
      syncStatus: 'Synced with 2 linked devices.',
      factsSummary: 'Morning habit done · Readings open · 15 facts',
      onSync: () {},
      onRestore: () {},
      onJoin: () {},
      onRefresh: () {},
    ),
    width: 1120,
    height: 1160,
  );
  slideGolden(
    'pick_target_cross_device',
    PickTargetScreen(
      onBack: nav.onBack,
      apps: [
        const RuleTarget(
          name: 'Instagram',
          package: 'com.instagram.android',
          badge: 'Phone',
          icon: Icons.camera_alt_outlined,
        ),
        const RuleTarget(
          name: 'Discord',
          package: 'com.discord',
          badge: 'Phone',
          icon: Icons.forum_outlined,
        ),
        RuleTarget(
          name: 'Vesktop',
          package: 'vesktop',
          badge: 'Desktop',
          icon: Icons.computer_rounded,
          image: Uint8List.fromList(_carriedDesktopIcon),
        ),
        RuleTarget(
          name: 'Steam',
          package: 'steam',
          badge: 'Desktop',
          icon: Icons.computer_rounded,
          image: Uint8List.fromList(_carriedDesktopIcon),
        ),
        const RuleTarget(
          name: 'Twitch',
          package: 'tv.twitch.android.app',
          badge: 'All devices',
          icon: Icons.live_tv,
        ),
      ],
      selectedAppIds: const {'com.discord', 'vesktop'},
    ),
    width: 390,
    height: 820,
  );
  slideGolden(
    'rules_header_sync',
    RulesHomeScreen(
      onTab: nav.onTab,
      onExtensions: () {},
      onSync: () {},
      rules: const [
        RuleCardView(
          id: 'discord',
          tag: 'Enforced',
          tone: LockinTone.accent,
          status: 'Live',
          title: 'Evening Habits',
          summary:
              'Discord and Vesktop stay blocked until evening habits are done.',
        ),
      ],
    ),
    width: 390,
    height: 560,
  );
  slideGolden(
    'linux_device_protection',
    DeviceProtectionScreen(
      onBack: nav.onBack,
      on: true,
      badge: 'On',
      headline: 'Lock-In guards itself.',
      body: 'Root daemon is on, so every shield below is enforced.',
      meta: 'Root daemon on',
      turnOffDetail: 'Turning it off takes your passphrase, then buddy approval, then a 1 hour wait.',
      onTurnOff: () {},
      onLevels: () {},
      emergencyTitle: 'Emergency code',
      onEmergency: () {},
      protectAppOverwrite: true,
      protectAppOverwriteDetail:
          'Locks installed binaries, pacman upgrades, and Android signing key',
      onProtectAppOverwriteChanged: (_) {},
      enforced: const [
        EnforcedLine(
          icon: Icons.memory_outlined,
          title: 'The lock daemon cannot be stopped',
        ),
        EnforcedLine(
          icon: Icons.folder_off_outlined,
          title: 'Policy files are frozen',
        ),
        EnforcedLine(
          icon: Icons.schedule_rounded,
          title: 'Date and time are locked',
        ),
        EnforcedLine(
          icon: Icons.file_download_off_outlined,
          title: 'BitTorrent clients are blocked',
        ),
        EnforcedLine(
          icon: Icons.language_rounded,
          title: 'Managed browser policies are enforced',
        ),
        EnforcedLine(
          icon: Icons.dns_outlined,
          title: 'Encrypted DNS bypass (DoH/DoT) is blocked',
        ),
      ],
    ),
    width: 1120,
    height: 1020,
  );
  goldenTest(
    'rule_basic_advanced_on',
    fileName: 'rule_basic_advanced_on',
    pumpBeforeTest: (tester) async {
      await pumpNTimes(2)(tester);
      await tester.tap(find.byKey(const Key('editor-mode-basic')));
      await pumpNTimes(2)(tester);
    },
    builder: () => GoldenTestGroup(
      columns: 1,
      children: [
        GoldenTestScenario(
          name: 'rule_basic_advanced_on',
          constraints: const BoxConstraints.tightFor(width: 390, height: 2750),
          child: RuleEditorScreen(
            onBack: nav.onBack,
            draft: const RuleDraft(
              id: 'rule-basic-adv',
              title: 'Evening social block',
              targets: [
                RuleTarget(
                  name: 'Instagram',
                  package: 'com.instagram.android',
                  icon: Icons.camera_alt_outlined,
                ),
              ],
              when: 1,
              startMinute: 21 * 60,
              endMinute: 7 * 60,
              keywords: ['reels'],
              profileId: 'work',
              buddy: true,
            ),
            profiles: const {'work': 'Work', 'weekend': 'Weekend'},
          ),
        ),
      ],
    ),
  );
  slideGolden(
    'calendar_section',
    CalendarSection(
      gapMinutes: 30,
      unloggedMinutes: 60,
      failClosed: true,
      onGapMinutesChanged: (_) {},
      onUnloggedMinutesChanged: (_) {},
      onFailClosedChanged: (_) {},
      onOpenSettings: () {},
    ),
    height: 780,
  );
  slideGolden(
    'calendar_settings',
    CalendarSettingsScreen(
      onBack: () {},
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
    height: 2200,
  );
  slideGolden(
    'download_protection',
    DownloadProtectionScreen(
      onBack: () {},
      onChanged: (_) {},
      onRefresh: () {},
      onRequestAccess: () {},
      onClear: (_) {},
      onQuarantine: (_) {},
      onSetupShizuku: () {},
      protectionOn: true,
      view: const DownloadProtectionView(
        useShizuku: true,
        shizukuUp: true,
        watcherOk: true,
        detectYoutube: true,
        items: [
          DownloadQueueViewItem(
            id: '1',
            name: 'ytimg-clip.mp4',
            path: '/storage/emulated/0/Download/ytimg-clip.mp4',
            mime: 'video/mp4',
            sourcePackage: 'com.android.chrome',
            tags: ['youtube', 'video'],
            risky: true,
            observedAtUnixMs: 0,
          ),
        ],
      ),
    ),
    height: 1760,
  );
  slideGolden(
    'driving',
    DrivingScreen(
      capKmh: 120,
      graceKmh: 10,
      liveLimits: true,
      passengerMode: false,
      tripMode: DrivingTripMode.auto,
      packId: 'ca-on',
      packController: TextEditingController(text: 'ca-on'),
      onLiveLimitsChanged: (_) {},
      onPassengerModeChanged: (_) {},
      onTripModeChanged: (_) {},
      onSavePack: () {},
      onBack: () {},
    ),
    height: 1180,
  );
  slideGolden(
    'calendar_quick_log',
    CalendarQuickLogScreen(
      onBack: () {},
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
    height: 980,
  );
  slideGolden(
    'health_connect_section',
    HealthConnectSection(
      checks: const [
        CalorieRangeCheck(metric: 'nutrition', windowDays: 1, maxKcal: 2000),
        CalorieRangeCheck(metric: 'nutrition', windowDays: 7, maxKcal: 12000),
      ],
      maxDaysSinceWorkout: 3,
      failClosed: true,
      onChecksChanged: (_) {},
      onMaxDaysChanged: (_) {},
      onFailClosedChanged: (_) {},
      onRequestAccess: () {},
    ),
    height: 760,
  );
  slideGolden(
    'wearable_section',
    WearableSection(
      windowMinutes: 60,
      minBpm: 120,
      failClosed: true,
      onWindowMinutesChanged: (_) {},
      onMinBpmChanged: (_) {},
      onFailClosedChanged: (_) {},
    ),
    height: 640,
  );
  slideGolden(
    'app_lists',
    AppListsScreen(
      onBack: nav.onBack,
      lists: _previewLists,
      installed: _previewApps,
      categories: const {
        'com.instagram.android': ['social'],
        'com.discord': ['communication'],
        'com.whatsapp': ['communication'],
      },
      onCreate: _noop,
      onEdit: (_) {},
    ),
    height: 980,
  );
  slideGolden(
    'app_list_edit',
    AppListEditScreen(
      onBack: nav.onBack,
      existing: _previewLists.first,
      installed: _previewApps,
      categories: const {
        'com.instagram.android': ['social'],
        'com.discord': ['communication'],
        'com.reddit.frontpage': ['social'],
      },
      onSave: (_) async => null,
    ),
    height: 1400,
  );
}

const _previewApps = <RuleTarget>[
  RuleTarget(name: 'Instagram', package: 'com.instagram.android'),
  RuleTarget(name: 'Discord', package: 'com.discord'),
  RuleTarget(name: 'WhatsApp', package: 'com.whatsapp'),
  RuleTarget(name: 'Reddit', package: 'com.reddit.frontpage'),
];

final _previewLists = <AppListDefinition>[
  AppListDefinition(
    id: 'social',
    title: 'Social Media',
    builtin: true,
    autoMatchEnabled: true,
    autoCategoryIds: ['social'],
    appIds: ['com.instagram.android', 'com.reddit.frontpage'],
    excludedAppIds: ['com.reddit.frontpage'],
  ),
  AppListDefinition(
    id: 'messaging',
    title: 'Messaging',
    builtin: true,
    autoMatchEnabled: true,
    autoCategoryIds: ['communication'],
    appIds: ['com.discord', 'com.whatsapp'],
  ),
];

class _ValuePickerSlide extends StatelessWidget {
  const _ValuePickerSlide();

  @override
  Widget build(BuildContext context) {
    return const LockinScaffold(
      title: 'Pickers',
      onBack: _noop,
      body: SlideList(
        children: [
          SectionLabel(text: 'Passes'),
          ValuePicker<int>(
            values: [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10],
            selected: 3,
            label: _passLabel,
            onChanged: _ignore,
          ),
          SectionLabel(text: 'Pass length'),
          ValuePicker<int>(
            values: [5, 10, 15, 30, 45, 60, 90, 120, 180],
            selected: 15,
            label: _minuteLabel,
            onChanged: _ignore,
          ),
          SectionLabel(text: 'Wind Down'),
          ValuePicker<int>(
            values: [0, 5, 10, 15, 30, 45, 60],
            selected: 15,
            label: _windDownLabel,
          ),
        ],
      ),
    );
  }
}

/// The modal [pickClock] opens, with the dial entry it always starts on.
/// The MediaQuery pins the phone portrait size and the 12-hour clock, the same
/// way [pickClock] pins the 12-hour clock. Without it the dialog lays itself
/// out for the test runner's landscape view and the buttons run off frame.
class _ClockPickerSlide extends StatelessWidget {
  const _ClockPickerSlide();

  @override
  Widget build(BuildContext context) {
    return const Stack(
      children: [
        Positioned.fill(child: ColoredBox(color: Color(0xB3000000))),
        Center(
          child: MediaQuery(
            data: MediaQueryData(
              size: Size(390, 760),
              alwaysUse24HourFormat: false,
            ),
            child: TimePickerDialog(
              initialTime: TimeOfDay(hour: 21, minute: 0),
              initialEntryMode: TimePickerEntryMode.dial,
            ),
          ),
        ),
      ],
    );
  }
}

class _DisabledRowSlide extends StatelessWidget {
  const _DisabledRowSlide();

  @override
  Widget build(BuildContext context) {
    return const LockinScaffold(
      title: 'Not on this phone',
      onBack: _noop,
      body: SlideList(
        children: [
          SectionLabel(text: 'Friction'),
          LockinGroup(
            children: [
              DisabledRow(
                reason: 'Not available on this phone',
                child: GroupRow(
                  icon: Icons.hourglass_empty_rounded,
                  title: 'Pause before opening',
                  trailing: LockinSwitch(value: false),
                ),
              ),
              DisabledRow(
                reason: 'Not available on this phone',
                child: GroupRow(
                  icon: Icons.notifications_active_outlined,
                  title: 'Notify',
                ),
              ),
            ],
          ),
          SectionLabel(text: 'Wind Down'),
          DisabledRow(
            reason: 'Not available on this phone',
            child: ValuePicker<int>(
              values: [0, 5, 10, 15, 30, 45, 60],
              selected: 15,
              label: _windDownLabel,
            ),
          ),
        ],
      ),
    );
  }
}

class _GroupedCheckListSlide extends StatelessWidget {
  const _GroupedCheckListSlide();

  @override
  Widget build(BuildContext context) {
    return const LockinScaffold(
      title: 'Unlock ways',
      onBack: _noop,
      body: SlideList(
        children: [
          GroupedCheckList<String>(
            groups: _checkGroups,
            selected: {'nfc', 'accessibility'},
            onToggle: _ignore,
          ),
        ],
      ),
    );
  }
}

class _AppRowSlide extends StatelessWidget {
  const _AppRowSlide();

  @override
  Widget build(BuildContext context) {
    return const LockinScaffold(
      title: 'Allowed at night',
      onBack: _noop,
      body: SlideList(
        children: [
          SectionLabel(text: 'Allowed'),
          AppRow(
            icon: Icons.chat_outlined,
            title: 'Messages',
            subtitle: 'Always allowed',
          ),
          AppRow(
            icon: Icons.map_outlined,
            title: 'Maps',
            subtitle: 'Allowed at night',
            trailing: 'Navigation',
          ),
          SectionLabel(text: 'Blocked'),
          AppRow(
            icon: Icons.photo_camera_outlined,
            title: 'Instagram',
            subtitle: 'Blocked after 9:00 pm',
            checked: true,
            onTap: _noop,
          ),
          AppRow(
            icon: Icons.videocam_outlined,
            title: 'TikTok',
            subtitle: 'Blocked after 9:00 pm',
            checked: false,
            onTap: _noop,
          ),
        ],
      ),
    );
  }
}

void _noop() {}

void _ignore<T>(T value) {}

String _passLabel(int value) => value == 0 ? 'Off' : '$value';

String _minuteLabel(int value) => '$value min';

String _windDownLabel(int value) => value == 0 ? 'Off' : '$value min';

const _checkGroups = <CheckGroup<String>>[
  CheckGroup<String>(
    title: 'Unlock ways',
    items: <CheckItem<String>>[
      CheckItem<String>(
        value: 'pass',
        title: 'Passphrase',
        subtitle: 'Typed every time',
        icon: Icons.password_outlined,
      ),
      CheckItem<String>(
        value: 'nfc',
        title: 'NFC tag',
        subtitle: 'Hold the Lock-In tag',
        icon: Icons.nfc_outlined,
      ),
      CheckItem<String>(
        value: 'qr',
        title: 'QR code',
        subtitle: 'Shown once',
        icon: Icons.qr_code_2_outlined,
      ),
    ],
  ),
  CheckGroup<String>(
    title: 'Protection ways',
    items: <CheckItem<String>>[
      CheckItem<String>(
        value: 'owner',
        title: 'Device owner',
        icon: Icons.admin_panel_settings_outlined,
      ),
      CheckItem<String>(
        value: 'accessibility',
        title: 'Accessibility',
        icon: Icons.accessibility_new_outlined,
      ),
      CheckItem<String>(
        value: 'usage',
        title: 'Usage access',
        icon: Icons.query_stats_outlined,
      ),
    ],
  ),
];
