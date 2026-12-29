import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lockin_ui/lockin_ui.dart';

Future<void> _pump(WidgetTester tester, Widget child) async {
  await tester.pumpWidget(
    MaterialApp(
      theme: LockinTheme.dark(),
      home: Scaffold(body: child),
    ),
  );
  await tester.pumpAndSettle();
}

void main() {
  group('PickTargetScreen', () {
    const testSurfaces = <RuleTarget>[
      RuleTarget(
        name: 'YouTube Shorts',
        package: 'youtube.com/shorts',
        detail: 'youtube.com/shorts',
        icon: Icons.smart_display_outlined,
        kind: 'host',
      ),
      RuleTarget(
        name: 'Instagram Reels',
        package: 'instagram.com/reels',
        detail: 'instagram.com/reels',
        icon: Icons.smart_display_outlined,
        kind: 'host',
      ),
    ];

    const testCategories = <RuleTarget>[
      RuleTarget(
        name: 'Adult content',
        package: 'adult',
        detail: 'Blocklist: Adult content (1,247 hosts)',
        icon: Icons.shield_rounded,
        kind: 'list',
      ),
      RuleTarget(
        name: 'Gambling',
        package: 'gambling',
        detail: 'Category: Gambling',
        icon: Icons.category_rounded,
        kind: 'category',
      ),
    ];

    testWidgets('renders surfaces section when surfaces provided', (
      tester,
    ) async {
      await _pump(
        tester,
        PickTargetScreen(
          apps: const [],
          surfaces: testSurfaces,
          onBack: () {},
          onSave: (apps, surfaces, lists, categories, domains) {},
        ),
      );

      // Check for surface items in the list (skipOffstage: false to find off-screen widgets)
      expect(find.text('YouTube Shorts', skipOffstage: false), findsOneWidget);
      expect(find.text('Instagram Reels', skipOffstage: false), findsOneWidget);
      expect(
        find.text('youtube.com/shorts', skipOffstage: false),
        findsOneWidget,
      );
    });

    testWidgets('renders categories section when categories provided', (
      tester,
    ) async {
      await _pump(
        tester,
        PickTargetScreen(
          apps: const [],
          categories: testCategories,
          onBack: () {},
          onSave: (apps, surfaces, lists, categories, domains) {},
        ),
      );

      // Check for category items in the list
      expect(find.text('Adult content', skipOffstage: false), findsOneWidget);
      expect(find.text('Gambling', skipOffstage: false), findsOneWidget);
    });

    testWidgets('keeps a selected site list that is only on the rule', (
      tester,
    ) async {
      await _pump(
        tester,
        PickTargetScreen(
          apps: const [],
          custom: const [
            RuleTarget(name: 'Block site list', package: 'porn', kind: 'list'),
          ],
          selectedListIds: const {'porn'},
          onBack: () {},
          onSave: (apps, surfaces, lists, categories, domains) {},
        ),
      );

      expect(find.text('Block site list', skipOffstage: false), findsWidgets);
      expect(
        find.textContaining('blocklists', skipOffstage: false),
        findsOneWidget,
      );
    });

    testWidgets('uses the catalog name when the rule label is generic', (
      tester,
    ) async {
      await _pump(
        tester,
        PickTargetScreen(
          apps: const [],
          categories: const [
            RuleTarget(name: 'Adult', package: 'porn', kind: 'list'),
          ],
          custom: const [
            RuleTarget(name: 'Block site list', package: 'porn', kind: 'list'),
          ],
          selectedListIds: const {'porn'},
          onBack: () {},
          onSave: (apps, surfaces, lists, categories, domains) {},
        ),
      );

      expect(find.text('Adult', skipOffstage: false), findsWidgets);
      expect(find.text('Block site list'), findsNothing);
    });

    testWidgets('Edit on a site list saves exceptions for that list', (
      tester,
    ) async {
      List<String>? saved;
      await _pump(
        tester,
        PickTargetScreen(
          apps: const [],
          categories: const [
            RuleTarget(
              name: 'Adult',
              package: 'porn',
              detail: 'Adult sites.',
              icon: Icons.shield_rounded,
              kind: 'list',
            ),
          ],
          onListAllows: (list, hosts) async {
            saved = hosts;
            expect(list.id, 'porn');
            return true;
          },
        ),
      );

      expect(find.text('Edit'), findsOneWidget);
      await tester.tap(find.text('Edit'));
      await tester.pump();
      await tester.pump(const Duration(milliseconds: 400));
      expect(find.text('Adult Exceptions'), findsOneWidget);
      await tester.enterText(
        find.byKey(const Key('list-exception-field')),
        'https://www.thp.ca/MYCHART/Authentication',
      );
      await tester.tap(find.byKey(const Key('list-exception-add')));
      await tester.pump();
      expect(find.text('thp.ca'), findsWidgets);
      await tester.tap(find.byKey(const Key('list-exception-done')));
      await tester.pump();
      await tester.pump();
      expect(saved, ['thp.ca']);
      expect(find.text('Except thp.ca'), findsOneWidget);
    });

    testWidgets('tapping surface adds it to selected', (tester) async {
      late List<RuleTarget> savedSurfaces;

      await _pump(
        tester,
        PickTargetScreen(
          apps: const [],
          surfaces: testSurfaces,
          onBack: () {},
          onSave: (apps, surfaces, lists, categories, domains) {
            savedSurfaces = surfaces;
          },
        ),
      );

      // Tap the surface in the list. No selected chips exist in this test,
      // so the text uniquely identifies the list item. Scroll into view first.
      final itemFinder = find.text('YouTube Shorts', skipOffstage: false);
      await tester.ensureVisible(itemFinder);
      await tester.pumpAndSettle();
      await tester.tap(itemFinder);
      await tester.pumpAndSettle();

      // Find and tap the save button
      await tester.tap(find.widgetWithText(LockinButton, 'Save 1 target'));
      await tester.pumpAndSettle();

      expect(savedSurfaces.length, 1);
      expect(savedSurfaces.first.name, 'YouTube Shorts');
      expect(savedSurfaces.first.kind, 'host');
    });

    testWidgets('tapping list category adds it to selected', (tester) async {
      late List<RuleTarget> savedLists;

      await _pump(
        tester,
        PickTargetScreen(
          apps: const [],
          categories: testCategories,
          onBack: () {},
          onSave: (apps, surfaces, lists, categories, domains) {
            savedLists = lists;
          },
        ),
      );

      // Tap the blocklist subscription in the list. No selected chips exist in this test,
      // so the text uniquely identifies the list item. Scroll into view first.
      final itemFinder = find.text('Adult content', skipOffstage: false);
      await tester.ensureVisible(itemFinder);
      await tester.pumpAndSettle();
      await tester.tap(itemFinder);
      await tester.pumpAndSettle();

      // Find and tap the save button
      await tester.tap(find.widgetWithText(LockinButton, 'Save 1 target'));
      await tester.pumpAndSettle();

      expect(savedLists.length, 1);
      expect(savedLists.first.name, 'Adult content');
      expect(savedLists.first.kind, 'list');
    });

    testWidgets('tapping detection category adds it to selected', (
      tester,
    ) async {
      late List<RuleTarget> savedCategories;

      await _pump(
        tester,
        PickTargetScreen(
          apps: const [],
          categories: testCategories,
          onBack: () {},
          onSave: (apps, surfaces, lists, categories, domains) {
            savedCategories = categories;
          },
        ),
      );

      // Tap the detection category in the list. No selected chips exist in this test,
      // so the text uniquely identifies the list item. Scroll into view first.
      final itemFinder = find.text('Gambling', skipOffstage: false);
      await tester.ensureVisible(itemFinder);
      await tester.pumpAndSettle();
      await tester.tap(itemFinder);
      await tester.pumpAndSettle();

      // Find and tap the save button
      await tester.tap(find.widgetWithText(LockinButton, 'Save 1 target'));
      await tester.pumpAndSettle();

      expect(savedCategories.length, 1);
      expect(savedCategories.first.name, 'Gambling');
      expect(savedCategories.first.kind, 'category');
    });

    testWidgets('hides surfaces section when empty', (tester) async {
      await _pump(
        tester,
        PickTargetScreen(
          apps: const [],
          surfaces: const [],
          onBack: () {},
          onSave: (apps, surfaces, lists, categories, domains) {},
        ),
      );

      // No surface items should be rendered
      expect(find.byType(GroupRow), findsNothing);
    });

    testWidgets('hides categories section when empty', (tester) async {
      await _pump(
        tester,
        PickTargetScreen(
          apps: const [],
          categories: const [],
          onBack: () {},
          onSave: (apps, surfaces, lists, categories, domains) {},
        ),
      );

      // No category items should be rendered
      expect(find.byType(GroupRow), findsNothing);
    });

    testWidgets('shows selected chips in SELECTED card', (tester) async {
      await _pump(
        tester,
        PickTargetScreen(
          apps: const [],
          surfaces: testSurfaces,
          categories: testCategories,
          selectedSurfaceIds: const {'youtube.com/shorts'},
          selectedListIds: const {'adult'},
          selectedCategoryIds: const {'gambling'},
          onBack: () {},
          onSave: (apps, surfaces, lists, categories, domains) {},
        ),
      );

      expect(find.text('SELECTED'), findsOneWidget);
      // The selected chips appear in the SELECTED card AND in their list sections.
      // Use findsAtLeast(1) to account for both the SELECTED chip and the list item.
      expect(find.text('YouTube Shorts', skipOffstage: false), findsAtLeast(1));
      expect(find.text('Adult content', skipOffstage: false), findsAtLeast(1));
      expect(find.text('Gambling', skipOffstage: false), findsAtLeast(1));
    });

    testWidgets('summary text updates correctly', (tester) async {
      await _pump(
        tester,
        PickTargetScreen(
          apps: const [],
          surfaces: testSurfaces,
          categories: testCategories,
          selectedSurfaceIds: const {'youtube.com/shorts'},
          selectedListIds: const {'adult'},
          selectedCategoryIds: const {'gambling'},
          onBack: () {},
          onSave: (apps, surfaces, lists, categories, domains) {},
        ),
      );

      // The summary should mention the picked items
      expect(find.textContaining('YouTube Shorts'), findsAtLeast(1));
      expect(find.textContaining('Adult content'), findsAtLeast(1));
      expect(find.textContaining('Gambling'), findsAtLeast(1));
    });

    testWidgets(
      'new rule defaults to Unblocked filter, keeps search scoped, and keeps ruled apps reachable',
      (tester) async {
        const apps = <RuleTarget>[
          RuleTarget(
            name: 'Instagram',
            package: 'com.instagram.android',
            detail: 'com.instagram.android',
          ),
          RuleTarget(
            name: 'Reddit',
            package: 'com.reddit.frontpage',
            detail: 'com.reddit.frontpage',
          ),
          RuleTarget(
            name: 'Kindle',
            package: 'com.amazon.kindle',
            detail: 'com.amazon.kindle',
          ),
        ];
        await _pump(
          tester,
          PickTargetScreen(
            apps: apps,
            ruledAppIds: const {'com.instagram.android'},
            onBack: () {},
            onSave: (apps, surfaces, lists, categories, domains) {},
          ),
        );

        // Defaults to Unblocked: Instagram is hidden, Reddit & Kindle shown.
        expect(find.text('Unblocked · 2'), findsOneWidget);
        expect(find.text('All · 3'), findsOneWidget);
        expect(find.text('Has rule · 1'), findsOneWidget);
        expect(find.text('Instagram', skipOffstage: false), findsNothing);
        expect(find.text('Reddit', skipOffstage: false), findsOneWidget);
        expect(find.text('Kindle', skipOffstage: false), findsOneWidget);

        // Search works inside the Unblocked filter (ruled app stays hidden).
        await tester.enterText(find.byType(TextField).first, 'insta');
        await tester.pumpAndSettle();
        expect(find.text('Instagram', skipOffstage: false), findsNothing);
        expect(find.text('No unblocked app matches that.'), findsOneWidget);

        // Switching to All reveals Instagram marked with "Has rule".
        await tester.tap(find.byKey(const Key('app-filter-all')));
        await tester.pumpAndSettle();
        expect(find.text('Instagram', skipOffstage: false), findsOneWidget);
        expect(find.text('Has rule', skipOffstage: false), findsOneWidget);

        // Switching to Has rule keeps search working inside ruled apps.
        await tester.tap(find.byKey(const Key('app-filter-ruled')));
        await tester.pumpAndSettle();
        expect(find.text('Instagram', skipOffstage: false), findsOneWidget);
        expect(find.text('Reddit', skipOffstage: false), findsNothing);
      },
    );

    testWidgets(
      'editing an existing rule defaults to All so current targets stay visible',
      (tester) async {
        const apps = <RuleTarget>[
          RuleTarget(
            name: 'Instagram',
            package: 'com.instagram.android',
            detail: 'com.instagram.android',
          ),
          RuleTarget(
            name: 'Kindle',
            package: 'com.amazon.kindle',
            detail: 'com.amazon.kindle',
          ),
        ];
        await _pump(
          tester,
          PickTargetScreen(
            apps: apps,
            selectedAppIds: const {'com.instagram.android'},
            ruledAppIds: const {'com.instagram.android'},
            onBack: () {},
            onSave: (apps, surfaces, lists, categories, domains) {},
          ),
        );

        expect(find.text('Instagram', skipOffstage: false), findsWidgets);
        expect(find.text('Kindle', skipOffstage: false), findsOneWidget);
        expect(find.text('Has rule', skipOffstage: false), findsOneWidget);
      },
    );
  });
}
