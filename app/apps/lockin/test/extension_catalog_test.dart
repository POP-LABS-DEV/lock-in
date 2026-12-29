import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:lockin/rules/pack_options.dart';
import 'package:lockin/settings/extension_catalog.dart';
import 'package:lockin_proto/lockin_proto.dart';

void main() {
  test('the lychnikon pack publishes done, enabled, and days since a miss', () {
    final entries = catalogEntries(
      File('assets/extensions.json').readAsStringSync(),
    );
    final row = entries.singleWhere(
      (entry) =>
          entry.manifest.id == 'lock-in.extension.chrisalexanderpop.lychnikon',
    );
    final ids = row.manifest.signals.map((spec) => spec.id).toList();
    expect(ids, contains('morning_done'));
    expect(ids, contains('morning_enabled'));
    expect(ids, contains('morning_days_since_miss'));
    expect(ids, contains('previous_evening_done'));
    expect(ids, contains('readings_days_since_miss'));
    expect(ids, contains('evening_plains_done'));
    expect(ids, hasLength(16));
    expect(
      row.manifest.signals
          .singleWhere((spec) => spec.id == 'previous_evening_done')
          .type,
      ValueType.VALUE_TYPE_BOOL,
    );
    expect(
      row.manifest.signals
          .singleWhere((spec) => spec.id == 'morning_done')
          .type,
      ValueType.VALUE_TYPE_BOOL,
    );
    expect(
      row.manifest.signals
          .singleWhere((spec) => spec.id == 'morning_days_since_miss')
          .type,
      ValueType.VALUE_TYPE_INT,
    );
  });

  test('the health connect pack publishes calorie windows and workouts', () {
    final entries = catalogEntries(
      File('assets/extensions.json').readAsStringSync(),
    );
    final row = entries.singleWhere(
      (entry) => entry.manifest.id == 'lock-in.extension.health_connect',
    );
    final ids = row.manifest.signals.map((spec) => spec.id).toSet();
    expect(ids, contains('nutrition_kcal_1d'));
    expect(ids, contains('nutrition_kcal_7d'));
    expect(ids, contains('active_kcal_30d'));
    expect(ids, contains('total_kcal_3d'));
    expect(ids, contains('days_since_workout'));
    expect(ids, contains('workouts_7d'));
    expect(ids, hasLength(19));
  });

  test('the wearable pack publishes heart-rate windows', () {
    final entries = catalogEntries(
      File('assets/extensions.json').readAsStringSync(),
    );
    final row = entries.singleWhere(
      (entry) => entry.manifest.id == 'lock-in.extension.wearable',
    );
    final ids = row.manifest.signals.map((spec) => spec.id).toList();
    expect(ids, [
      'hr_bpm',
      'hr_max_15m',
      'hr_max_60m',
      'sample_age_s',
      'watch_linked',
    ]);
    expect(
      row.manifest.signals
          .singleWhere((spec) => spec.id == 'watch_linked')
          .type,
      ValueType.VALUE_TYPE_BOOL,
    );
  });

  test('the namida pack is a companion with NamidaInstall config', () {
    final entries = catalogEntries(
      File('assets/extensions.json').readAsStringSync(),
    );
    final row = entries.singleWhere(
      (entry) => entry.manifest.id == 'lock-in.extension.com.msob7y.namida',
    );
    expect(row.manifest.configType, namidaConfigType);
    expect(row.pack.packageIds, [namidaPackageId]);
    expect(row.manifest.signals, isEmpty);
  });

  test('download protection publishes queue and watcher signals', () {
    final entries = catalogEntries(
      File('assets/extensions.json').readAsStringSync(),
    );
    final row = entries.singleWhere(
      (entry) => entry.manifest.id == 'lock-in.extension.download_protection',
    );
    final ids = row.manifest.signals.map((spec) => spec.id).toSet();
    expect(ids, contains('unreviewed_count'));
    expect(ids, contains('risky_present'));
    expect(ids, contains('minutes_since_last_ingress'));
    expect(ids, contains('watcher_ok'));
    expect(ids, hasLength(4));
  });

  test('the firefox browser pack covers all 23 firefox-class packages', () {
    final entries = catalogEntries(
      File('assets/extensions.json').readAsStringSync(),
    );
    final row = entries.singleWhere(
      (entry) => entry.manifest.id == 'lockin.user.browser.firefox',
    );
    expect(row.pack.packageIds, [
      'org.mozilla.firefox',
      'org.mozilla.firefox_beta',
      'org.mozilla.fenix',
      'org.mozilla.fenix.debug',
      'org.mozilla.fenix.nightly',
      'org.mozilla.fennec',
      'org.mozilla.fennec_aurora',
      'org.mozilla.fennec_fdroid',
      'org.mozilla.focus',
      'org.mozilla.focus.beta',
      'org.mozilla.focus.debug',
      'org.mozilla.focus.nightly',
      'org.mozilla.klar',
      'org.mozilla.reference.browser',
      'org.mozilla.reference.browser.debug',
      'org.torproject.torbrowser',
      'org.torproject.torbrowser_alpha',
      'org.gnu.icecat',
      'us.spotco.fennec_dos',
      'io.github.forkmaintainers.iceraven',
      'com.iode.firefox',
      'com.cookiejarapps.android.smartcookieweb',
      'com.qwant.liberty',
    ]);
  });

  test('the instagram social_app pack publishes surfaces, actuators, and rule targets', () {
    final entries = catalogEntries(
      File('assets/extensions.json').readAsStringSync(),
    );
    final row = entries.singleWhere(
      (entry) => entry.manifest.id == 'lock-in.extension.social.instagram',
    );
    expect(
      row.manifest.extensionClass,
      ExtensionClass.EXTENSION_CLASS_SOCIAL_APP,
    );
    expect(row.pack.packageIds, ['com.instagram.android']);
    expect(
      row.manifest.actuators,
      containsAll([
        ActuatorKind.ACTUATOR_KIND_OVERLAY,
        ActuatorKind.ACTUATOR_KIND_HIDE_SURFACE,
        ActuatorKind.ACTUATOR_KIND_REDIRECT,
        ActuatorKind.ACTUATOR_KIND_BROWSER_PAGE,
      ]),
    );
    final surfaceKeys = row.pack.surfaces.map((s) => s.key).toSet();
    expect(
      surfaceKeys,
      containsAll([
        'reels',
        'home_feed',
        'explore',
        'search',
        'stories',
        'stories_tray',
        'direct',
        'comments',
        'notifications',
        'profile',
        'create',
        'non_dm',
        'reels_button',
        'explore_button',
        'quick_snap_preview',
      ]),
    );
    final reels = row.pack.surfaces.singleWhere((s) => s.key == 'reels');
    expect(reels.requireVisible, isTrue);
    expect(reels.redirectBack, isTrue);
    expect(reels.hideViewIds, contains('com.instagram.android:id/clips_tab'));
    expect(reels.webPathPrefixes, contains('instagram.com/reels'));

    final bundle = PolicyBundle(
      extensions: [
        InstalledExtension(
          enabled: true,
          manifest: row.manifest,
          config: row.pack.writeToBuffer(),
        ),
      ],
    );
    expect(hideSurfaceKinds(bundle), contains('surface'));
    final fields = packFieldsFor(bundle);
    expect(
      fields.any((f) => f.extensionId == 'lock-in.extension.social.instagram'),
      isTrue,
    );
    final targets = socialAppSurfaces(bundle);
    expect(
      targets.any(
        (t) =>
            t.extensionId == 'lock-in.extension.social.instagram' &&
            t.kind == 'surface' &&
            t.package == 'non_dm',
      ),
      isTrue,
    );
    expect(row.pack.elements.map((e) => e.key), contains('home_reels_card'));
    expect(row.pack.defaultRedirectSurface, 'direct_inbox');
  });

  test('youtube and discord social_app packs decode surfaces, elements, controls, and call signals', () {
    final entries = catalogEntries(
      File('assets/extensions.json').readAsStringSync(),
    );

    final yt = entries.singleWhere(
      (entry) => entry.manifest.id == 'lock-in.extension.social.youtube',
    );
    expect(yt.pack.packageIds, ['com.google.android.youtube']);
    expect(yt.pack.webHosts, contains('youtube.com'));
    expect(yt.pack.defaultRedirectSurface, 'subscriptions');
    expect(
      yt.pack.elements.map((e) => e.key),
      containsAll([
        'shorts_tab',
        'shorts_shelf',
        'recommended_sidebar',
        'comments_section',
      ]),
    );
    expect(
      yt.pack.webControls.map((c) => c.key),
      containsAll([
        'rewrite_shorts_to_watch',
        'disable_autoplay',
        'force_audio_only',
        'hide_thumbnails',
      ]),
    );
    expect(
      yt.pack.webEntityRules.any((r) => r.selectorKind == 'channel'),
      isTrue,
    );

    final discord = entries.singleWhere(
      (entry) => entry.manifest.id == 'lock-in.extension.social.discord',
    );
    expect(discord.pack.packageIds, ['com.discord']);
    expect(discord.pack.webHosts, contains('discord.com'));
    expect(discord.pack.callSignals, isNotEmpty);
    expect(
      discord.manifest.signals.map((s) => s.id),
      containsAll([
        'in_call',
        'call_minutes_today',
        'call_session_minutes',
        'call_target',
      ]),
    );

    final bundle = PolicyBundle(
      extensions: [
        InstalledExtension(
          enabled: true,
          manifest: yt.manifest,
          config: yt.pack.writeToBuffer(),
        ),
        InstalledExtension(
          enabled: true,
          manifest: discord.manifest,
          config: discord.pack.writeToBuffer(),
        ),
      ],
    );
    final options = socialAppPacksFor(bundle);
    expect(options.length, 2);
    final ytOpt = options.singleWhere((o) => o.extensionId == yt.manifest.id);
    expect(ytOpt.controls.map((c) => c.key), contains('disable_autoplay'));
    expect(ytOpt.elements.map((e) => e.key), contains('shorts_shelf'));
    final dcOpt = options.singleWhere(
      (o) => o.extensionId == discord.manifest.id,
    );
    expect(
      dcOpt.entityKinds.map((k) => k.key),
      containsAll(['server', 'dm_user', 'group_dm']),
    );
  });
}
