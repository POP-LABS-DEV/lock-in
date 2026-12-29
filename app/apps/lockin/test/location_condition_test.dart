import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lockin_ui/lockin_ui.dart';

void main() {
  testWidgets(
    'a place choice is visible while location is off and selects Home',
    (tester) async {
      var node = const FlowNode(
        id: 'loc',
        category: FlowNodeCategory.condition,
        kind: FlowNodeKind.contextPlace,
        title: 'Location / Places',
        summary: 'Configure places',
      );
      await tester.pumpWidget(
        MaterialApp(
          theme: LockinTheme.dark(),
          home: Scaffold(
            body: StatefulBuilder(
              builder: (context, setState) {
                return FlowNodeConditionEditor(
                  node: node,
                  metadata: const RuleEditorMetadata(
                    contextPlaces: [
                      ContextPlaceOption(
                        id: 'home',
                        name: 'Home',
                        radiusMeters: 200,
                      ),
                    ],
                  ),
                  onChanged: (next) => setState(() => node = next),
                );
              },
            ),
          ),
        ),
      );

      expect(find.text('Off'), findsOneWidget);
      expect(find.text('Only at this place'), findsOneWidget);
      expect(find.text('Only away from it'), findsOneWidget);
      expect(find.text('After a daily visit'), findsOneWidget);
      expect(find.text('Home (200m)'), findsOneWidget);

      await tester.tap(find.text('Only at this place'));
      await tester.pump();

      expect(node.params['placeIds'], ['home']);
      expect(node.params['locationMode'], 'insideAny');
      expect(node.summary, 'Only at Home');
      expect(find.text('Only at Home'), findsOneWidget);

      await tester.tap(find.text('Only away from it'));
      await tester.pump();

      expect(node.params['locationMode'], 'outsideAll');
      expect(node.params['placeIds'], ['home']);
      expect(node.summary, 'Only away from Home');
    },
  );
}
