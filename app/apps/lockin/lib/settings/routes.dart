import 'package:go_router/go_router.dart';

import '../platform/capabilities.dart';
import '../device/levels_page.dart';
import '../device/nfc_page.dart';
import '../device/qr_page.dart';
import 'desktop_permissions_page.dart';
import '../device/device_owner_protection_page.dart';
import '../device/protect_page.dart';
import '../device/protection_page.dart';
import '../device/phone_owner_page.dart';
import '../device/setup_page.dart';
import 'account_page.dart';
import 'alarm_sounds_page.dart';
import 'always_open_page.dart';
import 'app_updates_page.dart';
import 'browsers_page.dart';
import 'download_protection_page.dart';
import 'driving_page.dart';
import 'extension_settings_page.dart';
import 'extensions_page.dart';
import 'calendar_page.dart';
import 'devices_page.dart';
import 'block_screen_page.dart';
import 'legal_page.dart';
import 'privacy_security_page.dart';
import 'settings_page.dart';
import 'decommission_page.dart';
import 'emergency_page.dart';
import 'edit_challenge_page.dart';
import 'turn_off_page.dart';

final settingsRoutes = <RouteBase>[
  GoRoute(
    path: '/settings',
    builder: (context, state) => const SettingsHomePage(),
    routes: [
      GoRoute(
        path: 'setup',
        builder: (context, state) => PlatformCapabilities.isMacOS
            ? const MacPermissionsPage(title: 'Setup')
            : const SetupPage(),
      ),
      GoRoute(
        path: 'phone-owner',
        builder: (context, state) => const PhoneOwnerPage(),
      ),
      GoRoute(
        path: 'permissions',
        builder: (context, state) => const SettingsPermissionsPage(),
      ),
      GoRoute(
        path: 'device',
        builder: (context, state) => const DeviceProtectionPage(),
      ),
      GoRoute(
        path: 'protect',
        builder: (context, state) => const ProtectPage(),
      ),
      GoRoute(
        path: 'device-owner-protection',
        builder: (context, state) => const DeviceOwnerProtectionPage(),
      ),
      GoRoute(
        path: 'account',
        builder: (context, state) => const AccountPage(),
      ),
      GoRoute(
        path: 'devices',
        builder: (context, state) => const DevicesPage(),
      ),
      GoRoute(
        path: 'block-screen',
        builder: (context, state) => const BlockScreenPage(),
      ),
      GoRoute(
        path: 'alarm-sounds',
        builder: (context, state) => const AlarmSoundsPage(),
      ),
      GoRoute(
        path: 'browsers',
        builder: (context, state) => const BrowsersLinksPage(),
      ),
      GoRoute(
        path: 'always-open',
        builder: (context, state) => const AlwaysOpenPage(),
      ),
      GoRoute(
        path: 'extensions',
        builder: (context, state) => const ExtensionsPage(),
      ),
      GoRoute(
        path: 'extension-settings',
        builder: (context, state) => const ExtensionSettingsPage(),
      ),
      GoRoute(
        path: 'download-protection',
        builder: (context, state) => const DownloadProtectionPage(),
      ),
      GoRoute(
        path: 'driving',
        builder: (context, state) => const DrivingSettingsPage(),
      ),
      GoRoute(
        path: 'calendar',
        builder: (context, state) => const CalendarSettingsPage(),
      ),
      GoRoute(
        path: 'turn-off',
        builder: (context, state) =>
            TurnOffPage(targetLevelId: state.uri.queryParameters['to'] ?? ''),
      ),
      GoRoute(
        path: 'edit-challenge',
        builder: (context, state) => EditChallengePage(
          editId: state.uri.queryParameters['id'] ?? '',
          kind: state.uri.queryParameters['kind'] ?? '',
          sentence: state.uri.queryParameters['sentence'] ?? '',
          entity: state.uri.queryParameters['entity'] ?? '',
        ),
      ),
      GoRoute(
        path: 'nfc',
        builder: (context, state) => NfcKeyPage(
          targetLevelId: state.uri.queryParameters['to'] ?? '',
          editId: state.uri.queryParameters['edit'] ?? '',
        ),
      ),
      GoRoute(
        path: 'qr',
        builder: (context, state) => QrKeyPage(
          camera: qrCamera,
          targetLevelId: state.uri.queryParameters['to'] ?? '',
          editId: state.uri.queryParameters['edit'] ?? '',
        ),
      ),
      GoRoute(path: 'levels', builder: (context, state) => const LevelsPage()),
      GoRoute(
        path: 'decommission',
        builder: (context, state) => const DecommissionPage(),
        routes: [
          GoRoute(
            path: 'unlock',
            builder: (context, state) => const DecommissionUnlockPage(),
          ),
        ],
      ),
      GoRoute(
        path: 'emergency',
        builder: (context, state) => const EmergencyCodePage(),
      ),
      GoRoute(
        path: 'privacy-security',
        builder: (context, state) => const PrivacySecurityPage(),
      ),
      GoRoute(
        path: 'legal',
        builder: (context, state) => LegalPage(
          initialTab: LegalPage.tabFromQuery(state.uri.queryParameters['tab']),
        ),
      ),
      GoRoute(
        path: 'updates',
        builder: (context, state) => const AppUpdatesPage(),
      ),
    ],
  ),
];
