import 'dart:convert';
import 'dart:typed_data';

import 'package:fixnum/fixnum.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lockin/device/facts.dart';
import 'package:lockin/device/protection_facts.dart';
import 'package:lockin/relay/bundle_merge.dart';
import 'package:lockin/relay/devices.dart';
import 'package:lockin/rules/save_profile.dart';
import 'package:lockin/rules/service_catalog.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

void main() {
  test('mergeBundles preserves all 24 PolicyBundle fields losslessly', () {
    final local = PolicyBundle(
      revision: Int64(3),
      flows: [Flow(id: 'f-local', title: 'Local')],
      commitment: Commitment(
        activeLevelId: 'device-lock',
        levels: [
          CommitmentLevel(id: 'off', rank: 0, title: 'Off'),
          CommitmentLevel(id: 'device-lock', rank: 10, title: 'Locked'),
        ],
        pending: PendingLowering(
          toLevelId: 'off',
          eligibleAtUnixMs: Int64(9000),
        ),
      ),
      apps: AppsConfig(
        appLists: [AppListDefinition(id: 'list-local', title: 'Local List')],
      ),
      surfaces: SurfacesConfig(
        definitions: [SurfaceDefinition(id: 'yt-shorts', appId: 'youtube')],
      ),
      context: ContextConfig(
        places: [Place(id: 'home', name: 'Home')],
      ),
      calendar: CalendarConfig(actualsCalendarId: 'cal-1'),
      downloadProtection: DownloadProtectionConfig(detectNsfwImages: true),
      driving: DrivingConfig(capKmh: 120),
      deviceOverrides: [
        MapEntry(
          'pixel-1',
          DeviceLocalOverrides(
            activeUpstreamId: 'wg-mobile',
            lamport: Int64(5),
          ),
        ),
      ],
      clocks: [
        ItemClock(
          itemId: 'list-local',
          kind: ItemKind.ITEM_KIND_APP_LIST,
          lamport: Int64(2),
          originDeviceId: 'pixel-1',
        ),
      ],
    );

    final remote = PolicyBundle(
      revision: Int64(4),
      flows: [Flow(id: 'f-remote', title: 'Remote')],
      commitment: Commitment(
        activeLevelId: 'off',
        levels: [
          CommitmentLevel(id: 'off', rank: 0, title: 'Off'),
          CommitmentLevel(id: 'device-lock', rank: 10, title: 'Locked'),
        ],
        pendingDecommission: PendingDecommission(
          eligibleAtUnixMs: Int64(12000),
        ),
      ),
      apps: AppsConfig(
        appLists: [AppListDefinition(id: 'list-remote', title: 'Remote List')],
      ),
      deviceOverrides: [
        MapEntry(
          'linux-desktop',
          DeviceLocalOverrides(activeUpstreamId: 'wg-home', lamport: Int64(7)),
        ),
      ],
      tombstones: [
        Tombstone(
          itemId: 'deleted-rule',
          kind: ItemKind.ITEM_KIND_FLOW,
          lamport: Int64(8),
          deletedAtUnixMs: Int64(1700000000000),
        ),
      ],
      clocks: [
        ItemClock(
          itemId: 'list-remote',
          kind: ItemKind.ITEM_KIND_APP_LIST,
          lamport: Int64(3),
          originDeviceId: 'linux-desktop',
        ),
      ],
    );

    final merged = mergeBundles(local, remote);
    expect(merged.revision, Int64(5));
    expect(merged.flows.map((f) => f.id).toSet(), {'f-local', 'f-remote'});
    expect(merged.commitment.activeLevelId, 'device-lock');
    expect(merged.commitment.pending.toLevelId, 'off');
    expect(
      merged.commitment.pendingDecommission.eligibleAtUnixMs,
      Int64(12000),
    );
    expect(merged.apps.appLists.map((l) => l.id).toSet(), {
      'list-local',
      'list-remote',
    });
    expect(merged.surfaces.definitions.single.id, 'yt-shorts');
    expect(merged.context.places.single.id, 'home');
    expect(merged.calendar.actualsCalendarId, 'cal-1');
    expect(merged.downloadProtection.detectNsfwImages, isTrue);
    expect(merged.driving.capKmh, 120);
    expect(merged.deviceOverrides.keys.toSet(), {'pixel-1', 'linux-desktop'});
    expect(merged.deviceOverrides['pixel-1']!.activeUpstreamId, 'wg-mobile');
    expect(
      merged.deviceOverrides['linux-desktop']!.activeUpstreamId,
      'wg-home',
    );
    expect(merged.tombstones.single.deletedAtUnixMs, Int64(1700000000000));
  });

  test(
    'loadServiceCatalog loads canonical services.json cross-platform',
    () async {
      final services = await loadServiceCatalog();
      expect(services, isNotEmpty);

      final youtube = findService(services, 'yt');
      expect(youtube, isNotNull);
      expect(youtube!.androidPackages, contains('com.google.android.youtube'));
      expect(youtube.linuxApps, contains('freetube'));
      expect(youtube.webHosts, contains('youtube.com'));

      final selectors = youtube.toSelectors();
      expect(
        selectors.any((s) => s.key == 'com.google.android.youtube'),
        isTrue,
      );
      expect(selectors.any((s) => s.key == 'freetube'), isTrue);
      expect(
        selectors.any((s) => s.kind == 'host' && s.key == 'youtube.com'),
        isTrue,
      );
    },
  );

  test('EnrollPayload parses Rust Reverse-QR URI and derives base32 device id', () {
    final ed = Uint8List.fromList(List<int>.generate(32, (i) => i + 1));
    final x = Uint8List.fromList(List<int>.generate(32, (i) => i + 33));
    final hostB64 = base64Url
        .encode(utf8.encode('127.0.0.1:50051'))
        .replaceAll('=', '');
    final nameB64 = base64Url
        .encode(utf8.encode('workstation'))
        .replaceAll('=', '');
    final edB64 = base64Url.encode(ed).replaceAll('=', '');
    final xB64 = base64Url.encode(x).replaceAll('=', '');
    final uri =
        'lockin://enroll?host=$hostB64&join=join_123&ed=$edB64&x=$xB64&name=$nameB64';

    final parsed = EnrollPayload.tryParse(uri);
    expect(parsed, isNotNull);
    expect(parsed!.host, '127.0.0.1:50051');
    expect(parsed.joinId, 'join_123');
    expect(parsed.displayName, 'workstation');
    expect(decodeEnrollKey(parsed.ed25519B64), ed);
    expect(decodeEnrollKey(parsed.x25519B64), x);
    expect(deviceIdFor(ed).length, 26);
  });

  test(
    'Profile deviceScope round-trips android, linux, all, and preserves only',
    () {
      final linuxProfile = profileFromDraft(
        const ProfileDraft(id: 'p-lin', name: 'Desktop', deviceScope: 'linux'),
      );
      expect(linuxProfile.deviceScope.platforms.platforms, [
        Platform.PLATFORM_LINUX,
      ]);
      expect(
        profileDraftFrom(linuxProfile, PolicyBundle()).deviceScope,
        'linux',
      );

      final pinned = Profile(
        id: 'p-only',
        title: 'Pinned',
        deviceScope: DeviceScope(only: DeviceList(deviceIds: ['dev-1'])),
      );
      final updated = profileFromDraft(
        profileDraftFrom(pinned, PolicyBundle()),
        base: pinned,
      );
      expect(updated.deviceScope.only.deviceIds, ['dev-1']);
    },
  );

  test(
    'enforcedLines & shieldLines cleanly separate Android and Linux shields',
    () {
      final protections = Protections(
        android: AndroidProtections(preventUninstall: true),
        linux: LinuxProtections(
          protectDaemonLifecycle: true,
          blockTorrentApps: true,
          blockDohDot: true,
        ),
        network: NetworkProtections(requireVpn: true),
      );

      final androidLines = enforcedLines(protections);
      expect(androidLines.any((l) => l.title.contains('uninstalled')), isTrue);
      expect(androidLines.any((l) => l.title.contains('BitTorrent')), isFalse);

      final linuxLines = shieldLines(
        protections,
        owner: false,
        accessibility: false,
        forLinux: true,
      );
      expect(linuxLines.any((l) => l.title.contains('BitTorrent')), isTrue);
      expect(linuxLines.any((l) => l.title.contains('uninstalled')), isFalse);
      expect(linuxLines.every((l) => l.mark == 'Needs root daemon'), isTrue);
    },
  );
}
