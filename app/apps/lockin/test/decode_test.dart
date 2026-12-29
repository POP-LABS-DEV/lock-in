import 'dart:typed_data';

import 'package:flutter/material.dart' hide Flow;
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';
import 'package:test/test.dart';

import 'package:lockin/rules/decode.dart';

void main() {
  group('decodeBundle', () {
    test('returns empty PolicyBundle for empty bytes', () {
      final bundle = decodeBundle(Uint8List(0));
      expect(bundle.flows, isEmpty);
    });

    test('round-trips a valid PolicyBundle', () {
      final original = PolicyBundle(
        flows: [Flow(id: 'flow-1', title: 'Block Reddit')],
      );
      final decoded = decodeBundle(
        Uint8List.fromList(original.writeToBuffer()),
      );
      expect(decoded.flows, hasLength(1));
      expect(decoded.flows.single.id, 'flow-1');
      expect(decoded.flows.single.title, 'Block Reddit');
    });

    test('throws FormatException on corrupt bytes', () {
      expect(
        () => decodeBundle(Uint8List.fromList([0xff, 0x00, 0x01, 0x02])),
        throwsA(isA<FormatException>()),
      );
    });
  });

  group('extractSurfaces', () {
    test('returns empty list when bundle has no surfaces', () {
      final bundle = PolicyBundle();
      final surfaces = extractSurfaces(bundle);
      expect(surfaces, isEmpty);
    });

    test('extracts surface targets from SurfacesConfig', () {
      final bundle = PolicyBundle(
        surfaces: SurfacesConfig(
          definitions: [
            SurfaceDefinition(
              id: 'youtube-shorts',
              displayName: 'YouTube Shorts',
              webHosts: ['youtube.com'],
              webPathPrefixes: ['/shorts'],
            ),
            SurfaceDefinition(
              id: 'instagram-reels',
              displayName: 'Instagram Reels',
              webHosts: ['instagram.com'],
              webPathPrefixes: ['/reels'],
            ),
          ],
        ),
      );

      final surfaces = extractSurfaces(bundle);
      expect(surfaces.length, 2);

      expect(surfaces[0].name, 'YouTube Shorts');
      expect(surfaces[0].package, 'youtube.com/shorts');
      expect(surfaces[0].kind, 'host');
      expect(surfaces[0].icon, Icons.smart_display_rounded);

      expect(surfaces[1].name, 'Instagram Reels');
      expect(surfaces[1].package, 'instagram.com/reels');
      expect(surfaces[1].kind, 'host');
    });

    test('handles multiple webHosts and webPathPrefixes per definition', () {
      final bundle = PolicyBundle(
        surfaces: SurfacesConfig(
          definitions: [
            SurfaceDefinition(
              id: 'multi-surface',
              displayName: 'Multi Surface',
              webHosts: ['example.com', 'example.org'],
              webPathPrefixes: ['/path1', '/path2'],
            ),
          ],
        ),
      );

      final surfaces = extractSurfaces(bundle);
      expect(surfaces.length, 2);
      expect(surfaces[0].package, 'example.com/path1');
      expect(surfaces[1].package, 'example.org/path2');
    });

    test('handles mismatched webHosts and webPathPrefixes lengths', () {
      final bundle = PolicyBundle(
        surfaces: SurfacesConfig(
          definitions: [
            SurfaceDefinition(
              id: 'mismatch',
              displayName: 'Mismatch',
              webHosts: ['a.com', 'b.com', 'c.com'],
              webPathPrefixes: ['/x', '/y'],
            ),
          ],
        ),
      );

      final surfaces = extractSurfaces(bundle);
      // Only min(webHosts.length, webPathPrefixes.length) entries
      expect(surfaces.length, 2);
    });
  });

  group('extractCategories', () {
    test('returns empty list when bundle has no web or categories', () {
      final bundle = PolicyBundle();
      final categories = extractCategories(bundle);
      expect(categories, isEmpty);
    });

    test('extracts blocklist subscriptions from WebConfig', () {
      final bundle = PolicyBundle(
        web: WebConfig(
          lists: [
            BlocklistSubscription(
              id: 'adult',
              title: 'Adult content',
              hostCount: 1247,
            ),
            BlocklistSubscription(
              id: 'ads',
              title: 'Advertising',
              hostCount: 5432,
            ),
          ],
        ),
      );

      final categories = extractCategories(bundle);
      expect(categories.length, 2);

      expect(categories[0].name, 'Adult content');
      expect(categories[0].package, 'adult');
      expect(categories[0].kind, 'list');
      expect(categories[0].icon, Icons.no_adult_content_rounded);
      expect(categories[0].detail, 'Blocklist: Adult content (1247 hosts)');

      expect(categories[1].name, 'Advertising');
      expect(categories[1].package, 'ads');
      expect(categories[1].kind, 'list');
    });

    test('extracts detection categories from CategorySet', () {
      final bundle = PolicyBundle(
        categories: CategorySet(
          categories: [
            Category(id: 'gambling', displayName: 'Gambling'),
            Category(id: 'violence', displayName: 'Violence'),
          ],
        ),
      );

      final categories = extractCategories(bundle);
      expect(categories.length, 2);

      expect(categories[0].name, 'Gambling');
      expect(categories[0].package, 'gambling');
      expect(categories[0].kind, 'category');
      expect(categories[0].icon, Icons.casino_rounded);
      expect(categories[0].detail, 'Category: Gambling');

      expect(categories[1].name, 'Violence');
      expect(categories[1].package, 'violence');
      expect(categories[1].kind, 'category');
    });

    test('extractViceCategories maps thresholds and adult', () {
      final bundle = PolicyBundle(
        categories: CategorySet(
          categories: [
            Category(
              id: 'adult',
              displayName: 'Adult',
              description: 'NSFW',
              threshold: 0.5,
            ),
            Category(
              id: 'gambling',
              displayName: 'Gambling',
              description: 'Slots',
              threshold: 0.02,
            ),
          ],
        ),
      );

      final cats = extractViceCategories(bundle);
      expect(cats, hasLength(2));
      expect(cats[0].id, 'adult');
      expect(cats[0].isAdult, isTrue);
      expect(cats[0].defaultCutoff, 0.5);
      expect(cats[1].id, 'gambling');
      expect(cats[1].isAdult, isFalse);
      expect(cats[1].defaultCutoff, 0.02);
      expect(catalogViceCutoff(cats), 0.02);
      expect(catalogAdultCutoff(cats), 0.5);
      expect(extractViceCategories(PolicyBundle()), isEmpty);
    });

    test('combines blocklist subscriptions and detection categories', () {
      final bundle = PolicyBundle(
        web: WebConfig(
          lists: [
            BlocklistSubscription(
              id: 'adult',
              title: 'Adult content',
              hostCount: 1247,
            ),
          ],
        ),
        categories: CategorySet(
          categories: [Category(id: 'gambling', displayName: 'Gambling')],
        ),
      );

      final categories = extractCategories(bundle);
      expect(categories.length, 2);
      expect(categories[0].kind, 'list');
      expect(categories[1].kind, 'category');
    });

    test('lists an installed site-list extension by its name', () {
      final bundle = PolicyBundle(
        extensions: [
          InstalledExtension(
            manifest: ExtensionManifest(
              id: 'lock-in.extension.list.porn',
              displayName: 'Adult',
              description: 'Adult sites.',
            ),
          ),
        ],
      );

      final categories = extractCategories(bundle);
      expect(categories, hasLength(1));
      expect(categories.single.name, 'Adult');
      expect(categories.single.package, 'porn');
      expect(categories.single.kind, 'list');
      expect(categories.single.extensionId, 'lock-in.extension.list.porn');
    });

    test('uses id as name when blocklist title is empty', () {
      final bundle = PolicyBundle(
        web: WebConfig(
          lists: [
            BlocklistSubscription(id: 'no-title', title: '', hostCount: 100),
          ],
        ),
      );

      final categories = extractCategories(bundle);
      expect(categories.length, 1);
      expect(categories[0].name, 'no-title');
      expect(categories[0].detail, 'Blocklist: no-title (100 hosts)');
    });
  });
}
