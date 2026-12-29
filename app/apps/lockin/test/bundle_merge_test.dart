import 'package:fixnum/fixnum.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lockin/relay/bundle_merge.dart';
import 'package:lockin_proto/lockin_proto.dart';

void main() {
  PolicyBundle level(String active, int revision) => PolicyBundle(
    revision: Int64(revision),
    commitment: Commitment(
      activeLevelId: active,
      levels: [
        CommitmentLevel(id: 'off', rank: 0),
        CommitmentLevel(id: 'device-lock', rank: 1),
      ],
    ),
  );

  ItemClock clock(
    ItemKind kind,
    String id,
    int lamport,
    String origin,
    int at,
  ) => ItemClock(
    itemId: id,
    kind: kind,
    lamport: Int64(lamport),
    originDeviceId: origin,
    updatedAtUnixMs: Int64(at),
  );

  test('different rules from each side both survive', () {
    final local = PolicyBundle(
      revision: Int64(1),
      flows: [Flow(id: 'phone-rule')],
      clocks: [clock(ItemKind.ITEM_KIND_FLOW, 'phone-rule', 1, 'phone', 100)],
    );
    final remote = PolicyBundle(
      revision: Int64(2),
      flows: [Flow(id: 'desktop-rule')],
      clocks: [
        clock(ItemKind.ITEM_KIND_FLOW, 'desktop-rule', 1, 'desktop', 90),
      ],
    );
    final merged = mergeBundles(local, remote);
    expect((merged.flows.map((flow) => flow.id).toList()..sort()), [
      'desktop-rule',
      'phone-rule',
    ]);
  });

  test('the newer edit time wins the same rule', () {
    final local = PolicyBundle(
      revision: Int64(1),
      flows: [Flow(id: 'rule', title: 'Phone')],
      clocks: [clock(ItemKind.ITEM_KIND_FLOW, 'rule', 1, 'phone', 500)],
    );
    final remote = PolicyBundle(
      revision: Int64(2),
      flows: [Flow(id: 'rule', title: 'Desktop')],
      clocks: [clock(ItemKind.ITEM_KIND_FLOW, 'rule', 90, 'desktop', 400)],
    );
    expect(mergeBundles(local, remote).flows.single.title, 'Phone');
  });

  test('a real edit time beats a counter-only stamp', () {
    final local = level('device-lock', 1)
      ..clocks.add(
        clock(
          ItemKind.ITEM_KIND_COMMITMENT_LEVEL,
          activeLevelClockId,
          2,
          'phone',
          9000,
        ),
      );
    final remote = level('off', 8)
      ..clocks.add(
        clock(
          ItemKind.ITEM_KIND_COMMITMENT_LEVEL,
          activeLevelClockId,
          310,
          'desktop',
          0,
        ),
      );
    expect(mergeBundles(local, remote).commitment.activeLevelId, 'device-lock');

    final olderOn = level('device-lock', 1)
      ..clocks.add(
        clock(
          ItemKind.ITEM_KIND_COMMITMENT_LEVEL,
          activeLevelClockId,
          2,
          'phone',
          100,
        ),
      );
    final newerOff = level('off', 2)
      ..clocks.add(
        clock(
          ItemKind.ITEM_KIND_COMMITMENT_LEVEL,
          activeLevelClockId,
          1,
          'desktop',
          200,
        ),
      );
    expect(mergeBundles(olderOn, newerOff).commitment.activeLevelId, 'off');

    final phoneOn = level('device-lock', 4)
      ..clocks.add(
        clock(
          ItemKind.ITEM_KIND_COMMITMENT_LEVEL,
          activeLevelClockId,
          3,
          'phone',
          0,
        ),
      );
    final desktopOff = level('off', 9)
      ..commitment.pending = PendingLowering(
        toLevelId: 'off',
        requestedAtUnixMs: Int64(1796790589418),
        eligibleAtUnixMs: Int64(1796790589418),
      )
      ..clocks.add(
        clock(
          ItemKind.ITEM_KIND_COMMITMENT_LEVEL,
          activeLevelClockId,
          310,
          'desktop',
          0,
        ),
      );
    final kept = mergeBundles(phoneOn, desktopOff);
    expect(kept.commitment.activeLevelId, 'device-lock');
    expect(kept.commitment.hasPending(), isFalse);
  });

  test('an enabled rule beats a higher counter that turned it off', () {
    final local = PolicyBundle(
      revision: Int64(1),
      flows: [Flow(id: 'rule', enabled: true, title: 'Phone')],
      clocks: [clock(ItemKind.ITEM_KIND_FLOW, 'rule', 1, 'phone', 0)],
    );
    final remote = PolicyBundle(
      revision: Int64(2),
      flows: [Flow(id: 'rule', enabled: false, title: 'Desktop')],
      clocks: [clock(ItemKind.ITEM_KIND_FLOW, 'rule', 40, 'desktop', 0)],
    );
    final merged = mergeBundles(local, remote);
    expect(merged.flows.single.enabled, isTrue);
    expect(merged.flows.single.title, 'Phone');
  });

  test('unstamped levels keep every shield that is on', () {
    final local = level('device-lock', 1);
    local.commitment.levels[1].protections = Protections(
      android: AndroidProtections(preventUninstall: true),
    );
    local.clocks.add(
      clock(ItemKind.ITEM_KIND_COMMITMENT_LEVEL, 'device-lock', 2, 'phone', 0),
    );
    final remote = level('off', 8);
    remote.commitment.levels[1].protections = Protections(
      android: AndroidProtections(lockDateTime: true),
    );
    remote.clocks.add(
      clock(
        ItemKind.ITEM_KIND_COMMITMENT_LEVEL,
        'device-lock',
        80,
        'desktop',
        0,
      ),
    );
    final android = mergeBundles(local, remote).commitment.levels
        .firstWhere((level) => level.id == 'device-lock')
        .protections
        .android;
    expect(android.preventUninstall, isTrue);
    expect(android.lockDateTime, isTrue);
  });

  test('a newer delete drops an item and a newer edit brings it back', () {
    final local = PolicyBundle(
      revision: Int64(1),
      flows: [Flow(id: 'rule')],
      clocks: [clock(ItemKind.ITEM_KIND_FLOW, 'rule', 3, 'phone', 100)],
    );
    final remote = PolicyBundle(
      revision: Int64(2),
      tombstones: [
        Tombstone(
          itemId: 'rule',
          kind: ItemKind.ITEM_KIND_FLOW,
          lamport: Int64(4),
          deletedAtUnixMs: Int64(200),
        ),
      ],
    );
    final deleted = mergeBundles(local, remote);
    expect(deleted.flows, isEmpty);

    final edited = PolicyBundle(
      revision: Int64(3),
      flows: [Flow(id: 'rule', title: 'Back')],
      clocks: [clock(ItemKind.ITEM_KIND_FLOW, 'rule', 1, 'phone', 300)],
    );
    expect(mergeBundles(edited, deleted).flows.single.title, 'Back');
  });

  test('places and app ids keep independent adds', () {
    final local = PolicyBundle(
      revision: Int64(1),
      context: ContextConfig(
        places: [Place(id: 'home', name: 'Home')],
      ),
      apps: AppsConfig(essentialAppIds: ['dialer']),
      clocks: [
        clock(ItemKind.ITEM_KIND_ENTRY, 'place:home', 1, 'phone', 10),
        clock(
          ItemKind.ITEM_KIND_ENTRY,
          'apps.essential:dialer',
          1,
          'phone',
          10,
        ),
      ],
    );
    final remote = PolicyBundle(
      revision: Int64(2),
      context: ContextConfig(
        places: [Place(id: 'work', name: 'Work')],
      ),
      apps: AppsConfig(essentialAppIds: ['browser']),
      clocks: [
        clock(ItemKind.ITEM_KIND_ENTRY, 'place:work', 1, 'desktop', 11),
        clock(
          ItemKind.ITEM_KIND_ENTRY,
          'apps.essential:browser',
          1,
          'desktop',
          11,
        ),
      ],
    );
    final merged = mergeBundles(local, remote);
    expect((merged.context.places.map((place) => place.id).toList()..sort()), [
      'home',
      'work',
    ]);
    expect(merged.apps.essentialAppIds, ['browser', 'dialer']);
  });

  test('guard rules and phone skins stay off the upload', () {
    final bundle = PolicyBundle(
      flows: [
        Flow(id: 'keep', title: 'Keep'),
        Flow(id: 'guard', tags: [guardTag]),
      ],
      extensions: [
        InstalledExtension(
          manifest: ExtensionManifest(id: 'lockin.phone.skin'),
        ),
      ],
      clocks: [
        ItemClock(
          itemId: 'guard',
          kind: ItemKind.ITEM_KIND_FLOW,
          lamport: Int64(1),
        ),
      ],
      tombstones: [
        Tombstone(
          itemId: 'lockin.phone.skin',
          kind: ItemKind.ITEM_KIND_EXTENSION,
          lamport: Int64(2),
        ),
      ],
    );
    final portable = portableBundle(bundle);
    expect(portable.flows.map((flow) => flow.id), ['keep']);
    expect(portable.extensions, isEmpty);
    expect(portable.clocks, isEmpty);
    expect(portable.tombstones, isEmpty);
    final mixed = mergeBundles(
      portable,
      PolicyBundle(flows: [Flow(id: 'other')]),
    );
    expect(mixed.flows.map((flow) => flow.id), isNot(contains('guard')));
    expect(
      mixed.extensions.where(
        (installed) =>
            installed.hasManifest() &&
            installed.manifest.id.startsWith(phoneSkinPrefix),
      ),
      isEmpty,
    );
  });
}
