import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lockin_ui/lockin_ui.dart';

ActiveBlockGroupView _evening() => const ActiveBlockGroupView(
  flowId: 'evening',
  title: 'Evening Prayers',
  cause: 'Missed evening prayers',
  entries: [
    ActiveBlockEntry(
      id: 'evening\u0000com.discord',
      flowId: 'evening',
      targetKey: 'com.discord',
      title: 'Discord',
      untilLabel: 'Until Thursday 6:00 AM',
      untilUnixMs: 1,
      icon: Icons.forum_outlined,
    ),
    ActiveBlockEntry(
      id: 'evening\u0000com.msob7y.namida',
      flowId: 'evening',
      targetKey: 'com.msob7y.namida',
      title: 'Namida',
      untilLabel: 'Until Thursday 6:00 AM',
      untilUnixMs: 1,
      icon: Icons.library_music_outlined,
    ),
  ],
);

void main() {
  test('site lists and raw keys use the names the rest of the app uses', () {
    expect(activeBlockTitle(targetKey: 'porn', rawTitle: 'porn'), 'Adult');
    expect(
      activeBlockTitle(
        targetKey: 'short-form-video',
        rawTitle: 'short-form-video',
      ),
      'Short Form Video',
    );
    expect(
      activeBlockTitle(
        targetKey: 'com.discord',
        rawTitle: 'com.discord',
        labels: const {'com.discord': 'Discord'},
      ),
      'Discord',
    );
    expect(
      activeBlockTitle(targetKey: 'instagram.com', rawTitle: 'instagram.com'),
      'instagram.com',
    );
  });

  testWidgets('the home card opens and does not dismiss in place', (
    tester,
  ) async {
    var opened = 0;
    await tester.pumpWidget(
      MaterialApp(
        theme: LockinTheme.dark(),
        home: Scaffold(
          body: ActiveBlocksCard(groups: [_evening()], onOpen: () => opened++),
        ),
      ),
    );

    expect(find.text('BLOCKED'), findsOneWidget);
    expect(find.text('Until Thursday 6:00 AM'), findsOneWidget);
    expect(find.text('2 blocks'), findsOneWidget);
    expect(find.textContaining('Discord'), findsOneWidget);
    expect(find.text('Open'), findsOneWidget);
    expect(find.byKey(const Key('active-blocks-dismiss')), findsNothing);
    expect(find.byType(LockinCard), findsOneWidget);

    await tester.tap(find.byKey(const Key('active-blocks-card')));
    await tester.pump();
    expect(opened, 1);
  });

  testWidgets('Dismiss stays off until a block is selected', (tester) async {
    List<ActiveBlockEntry>? dismissed;
    await tester.pumpWidget(
      MaterialApp(
        theme: LockinTheme.dark(),
        home: ActiveBlocksScreen(
          groups: [_evening()],
          onDismiss: (chosen) => dismissed = chosen,
        ),
      ),
    );

    expect(find.text('Blocked'), findsOneWidget);
    expect(find.text('Missed evening prayers'), findsOneWidget);
    expect(find.text('Discord'), findsOneWidget);
    expect(find.text('Namida'), findsOneWidget);
    expect(
      tester
          .widget<LockinButton>(find.byKey(const Key('active-blocks-dismiss')))
          .onPressed,
      isNull,
    );

    await tester.tap(find.text('Discord'));
    await tester.pump();
    await tester.tap(find.byKey(const Key('active-blocks-dismiss')));
    await tester.pump();

    expect(dismissed?.map((entry) => entry.targetKey).toList(), [
      'com.discord',
    ]);
  });

  testWidgets('All selects the rule, and Clear puts it back', (tester) async {
    List<ActiveBlockEntry>? dismissed;
    await tester.pumpWidget(
      MaterialApp(
        theme: LockinTheme.dark(),
        home: ActiveBlocksScreen(
          groups: [_evening()],
          onDismiss: (chosen) => dismissed = chosen,
        ),
      ),
    );

    await tester.tap(find.byKey(const Key('active-blocks-all-evening')));
    await tester.pump();
    await tester.tap(find.byKey(const Key('active-blocks-dismiss')));
    await tester.pump();
    expect(dismissed?.map((entry) => entry.targetKey).toList(), [
      'com.discord',
      'com.msob7y.namida',
    ]);

    await tester.tap(find.byKey(const Key('active-blocks-all-evening')));
    await tester.pump();
    expect(
      tester
          .widget<LockinButton>(find.byKey(const Key('active-blocks-dismiss')))
          .onPressed,
      isNull,
    );
  });

  testWidgets('Block again turns that dismissed block back on', (tester) async {
    DismissedBlock? restored;
    const zen = DismissedBlock(
      grantId: 'zen-grant',
      flowId: 'browse',
      targetKey: 'zen',
      title: 'Zen Browser',
      ruleTitle: 'Browsing',
      untilLabel: 'Until Thursday 6:00 AM',
      untilUnixMs: 1,
      icon: Icons.public_outlined,
    );
    await tester.pumpWidget(
      MaterialApp(
        theme: LockinTheme.dark(),
        home: ActiveBlocksScreen(
          groups: [_evening()],
          dismissed: const [zen],
          onDismiss: (_) {},
          onRestore: (block) => restored = block,
        ),
      ),
    );

    expect(find.text('DISMISSED'), findsOneWidget);
    expect(find.text('Zen Browser'), findsOneWidget);
    expect(find.textContaining('Browsing'), findsOneWidget);
    final restore = find.byKey(const Key('active-blocks-restore-zen-grant'));
    await tester.ensureVisible(restore);
    await tester.pump();
    await tester.tap(restore);
    await tester.pump();
    expect(restored?.grantId, 'zen-grant');
    expect(
      tester
          .widget<LockinButton>(find.byKey(const Key('active-blocks-dismiss')))
          .onPressed,
      isNull,
    );
  });

  testWidgets('dismissed rows stay when nothing is blocked now', (
    tester,
  ) async {
    await tester.pumpWidget(
      MaterialApp(
        theme: LockinTheme.dark(),
        home: const ActiveBlocksScreen(
          groups: [],
          dismissed: [
            DismissedBlock(
              grantId: 'zen-grant',
              flowId: 'browse',
              targetKey: 'zen',
              title: 'Zen Browser',
              ruleTitle: 'Browsing',
              untilLabel: 'Until Thursday 6:00 AM',
              untilUnixMs: 1,
            ),
          ],
          onDismiss: _ignore,
          onRestore: _keep,
        ),
      ),
    );

    expect(find.text('Nothing Blocked'), findsNothing);
    expect(find.text('Block again'), findsOneWidget);
    expect(find.byKey(const Key('active-blocks-dismiss')), findsNothing);
  });

  testWidgets('the card stays when only dismissed blocks remain', (
    tester,
  ) async {
    var opened = 0;
    await tester.pumpWidget(
      MaterialApp(
        theme: LockinTheme.dark(),
        home: Scaffold(
          body: ActiveBlocksCard(
            dismissed: const [
              DismissedBlock(
                grantId: 'zen-grant',
                flowId: 'browse',
                targetKey: 'zen',
                title: 'Zen Browser',
                ruleTitle: 'Browsing',
                untilLabel: 'Until Thursday 6:00 AM',
                untilUnixMs: 1,
              ),
            ],
            onOpen: () => opened++,
          ),
        ),
      ),
    );

    expect(find.text('DISMISSED'), findsOneWidget);
    expect(find.text('1 open'), findsOneWidget);
    expect(find.text('Open'), findsOneWidget);
    expect(find.text('BLOCKED'), findsNothing);
    expect(find.byKey(const Key('active-blocks-dismiss')), findsNothing);
    await tester.tap(find.byKey(const Key('active-blocks-card')));
    await tester.pump();
    expect(opened, 1);
  });

  testWidgets(
    'revamped screen shows time left, upcoming schedules, and non-dismissable strikes',
    (tester) async {
      String? openedRule;
      UpcomingBlockRow? openedUpcoming;
      await tester.pumpWidget(
        MaterialApp(
          theme: LockinTheme.dark(),
          home: ActiveBlocksScreen(
            groups: const [
              ActiveBlockGroupView(
                flowId: 'strike:com.reddit.frontpage',
                title: 'Strike suspension',
                cause: 'Too many blocked attempts',
                entries: [
                  ActiveBlockEntry(
                    id: 'strike:com.reddit.frontpage\u0000com.reddit.frontpage',
                    flowId: 'strike:com.reddit.frontpage',
                    targetKey: 'com.reddit.frontpage',
                    title: 'Reddit',
                    untilLabel: 'Until 4:30 pm',
                    untilUnixMs: 1,
                  ),
                ],
              ),
            ],
            quotas: const [
              ActiveQuotaRow(
                flowId: 'music-cap',
                targetKey: 'com.msob7y.namida',
                title: 'Namida',
                ruleTitle: 'Music Limit',
                remainingLabel: '1h 30m left',
                usedOfLimitLabel: '1h 30m of 3h',
                resetLabel: 'Resets at 4:00 am',
                fractionRemaining: 0.5,
                countsMedia: true,
              ),
            ],
            upcoming: const [
              UpcomingBlockRow(
                flowId: 'night:default:ramp',
                targetKey: '',
                title: 'Night Contract',
                ruleTitle: 'Night Contract',
                startsAtUnixMs: 1,
                endsAtUnixMs: 2,
                startsInLabel: 'In 45m',
                windowLabel: '10:00 pm – 6:30 am',
                isNight: true,
              ),
            ],
            onDismiss: (_) {},
            onOpenRule: (id) => openedRule = id,
            onOpenUpcoming: (row) => openedUpcoming = row,
          ),
        ),
      );

      // Strike group has no Dismiss footer and no All/Clear button.
      expect(find.byKey(const Key('active-blocks-dismiss')), findsNothing);
      expect(
        find.byKey(const Key('active-blocks-all-strike:com.reddit.frontpage')),
        findsNothing,
      );
      expect(find.text('Strike'), findsOneWidget);

      await tester.scrollUntilVisible(find.text('Namida'), 200);
      expect(find.text('1h 30m left'), findsOneWidget);
      expect(find.text('Counts background audio'), findsOneWidget);
      await tester.tap(find.text('Namida'));
      await tester.pump();
      expect(openedRule, 'music-cap');

      await tester.scrollUntilVisible(find.text('Night Contract'), 200);
      expect(find.text('In 45m'), findsOneWidget);
      await tester.tap(find.text('Night Contract'));
      await tester.pump();
      expect(openedUpcoming?.flowId, 'night:default:ramp');
    },
  );

  testWidgets('card displays TIME LEFT when only quotas are active', (
    tester,
  ) async {
    await tester.pumpWidget(
      MaterialApp(
        theme: LockinTheme.dark(),
        home: const Scaffold(
          body: ActiveBlocksCard(
            quotas: [
              ActiveQuotaRow(
                flowId: 'music-cap',
                targetKey: 'com.msob7y.namida',
                title: 'Namida',
                ruleTitle: 'Music Limit',
                remainingLabel: '1h 30m left',
                usedOfLimitLabel: '1h 30m of 3h',
                resetLabel: 'Resets at 4:00 am',
                fractionRemaining: 0.5,
                countsMedia: true,
              ),
            ],
          ),
        ),
      ),
    );
    expect(find.text('TIME LEFT'), findsOneWidget);
    expect(find.text('1h 30m left'), findsOneWidget);
    expect(find.text('1 limit'), findsOneWidget);
    expect(find.text('Namida'), findsOneWidget);
  });
}

void _ignore(List<ActiveBlockEntry> _) {}

void _keep(DismissedBlock _) {}
