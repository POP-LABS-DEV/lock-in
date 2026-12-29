import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lockin_ui/lockin_ui.dart';

void main() {
  testWidgets('discloses sharing before a keyboard submission', (tester) async {
    final sent = <String>[];
    await _pumpPanel(tester, RuleAssistantPanel(onSend: sent.add));

    expect(find.textContaining('rule’s context and your chat'), findsOneWidget);
    expect(_sendButton(tester).onPressed, isNull);
    await tester.enterText(find.byType(EditableText), '   ');
    await tester.pump();
    expect(_sendButton(tester).onPressed, isNull);
    await tester.testTextInput.receiveAction(TextInputAction.send);
    expect(sent, isEmpty);

    await tester.enterText(find.byType(EditableText), '  Change the limit.  ');
    await tester.testTextInput.receiveAction(TextInputAction.send);
    await tester.pump();
    expect(sent, ['Change the limit.']);
    expect(
      tester.widget<EditableText>(find.byType(EditableText)).controller.text,
      isEmpty,
    );
    expect(find.text('Change the limit.'), findsNothing);
  });

  testWidgets('can tab from the composer to Send and activate it', (
    tester,
  ) async {
    final sent = <String>[];
    await _pumpPanel(tester, RuleAssistantPanel(onSend: sent.add));
    await tester.enterText(find.byType(EditableText), 'Explain this rule.');
    await tester.pump();
    await tester.sendKeyEvent(LogicalKeyboardKey.tab);
    await tester.pump();
    await tester.sendKeyEvent(LogicalKeyboardKey.enter);
    await tester.pump();
    expect(sent, ['Explain this rule.']);
  });

  testWidgets('disables proposal actions and sending while busy', (
    tester,
  ) async {
    final events = <String>[];
    await _pumpPanel(
      tester,
      RuleAssistantPanel(
        messages: const [
          RuleAssistantMessage(text: 'Change the limit.', fromUser: true),
        ],
        changes: const ['30 minutes → 20 minutes'],
        busy: true,
        onSend: events.add,
        onApply: () => events.add('apply'),
        onSimulate: () => events.add('simulate'),
        onDismiss: () => events.add('dismiss'),
      ),
    );
    expect(find.text('Waiting for the assistant…'), findsOneWidget);
    expect(find.textContaining('online service'), findsNothing);
    expect(
      tester.widget<FilledButton>(_filledButton('Apply to Draft')).onPressed,
      isNull,
    );
    expect(
      tester.widget<FilledButton>(_filledButton('Simulate')).onPressed,
      isNull,
    );
    expect(
      tester
          .widget<TextButton>(find.widgetWithText(TextButton, 'Dismiss'))
          .onPressed,
      isNull,
    );

    await tester.enterText(find.byType(EditableText), 'Follow-up question');
    await tester.pump();
    expect(_sendButton(tester).onPressed, isNull);
    await tester.testTextInput.receiveAction(TextInputAction.send);
    expect(events, isEmpty);
    expect(
      tester.widget<EditableText>(find.byType(EditableText)).controller.text,
      'Follow-up question',
    );
  });

  testWidgets('proposal actions and close call the host independently', (
    tester,
  ) async {
    final events = <String>[];
    await _pumpPanel(
      tester,
      RuleAssistantPanel(
        messages: const [
          RuleAssistantMessage(text: 'Here is a proposal.', fromUser: false),
        ],
        changes: const ['30 minutes → 20 minutes'],
        error: 'Could not reach the assistant.',
        onSend: events.add,
        onSimulate: () => events.add('simulate'),
        onApply: () => events.add('apply'),
        onDismiss: () => events.add('dismiss'),
        onClose: () => events.add('close'),
      ),
    );
    expect(find.text('Unsaved'), findsOneWidget);
    expect(find.textContaining('without saving the rule'), findsOneWidget);
    expect(find.text('Could not reach the assistant.'), findsOneWidget);
    await tester.tap(find.text('Simulate'));
    await tester.tap(find.text('Apply to Draft'));
    await tester.tap(find.text('Dismiss'));
    await tester.tap(find.byTooltip('Close Rule Assistant'));
    expect(events, ['simulate', 'apply', 'dismiss', 'close']);
    expect(find.text('Unsaved'), findsOneWidget);
  });

  testWidgets('keeps the composer available in a short keyboard viewport', (
    tester,
  ) async {
    tester.view.physicalSize = const Size(320, 290);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    final sent = <String>[];
    await _pumpPanel(
      tester,
      RuleAssistantPanel(onSend: sent.add, onClose: () {}),
      textScale: const TextScaler.linear(2),
    );

    expect(find.textContaining('online service'), findsOneWidget);
    await tester.enterText(
      find.byType(EditableText),
      'Does it have exceptions?',
    );
    await tester.pump();
    await tester.tap(_filledButton('Send'));
    expect(sent, ['Does it have exceptions?']);
    expect(tester.takeException(), isNull);
  });

  testWidgets('follows new replies unless the user is reading earlier text', (
    tester,
  ) async {
    final messages = List.generate(
      24,
      (index) =>
          RuleAssistantMessage(text: 'Message $index', fromUser: index.isEven),
    );
    Future<void> pumpConversation() => _pumpPanel(
      tester,
      RuleAssistantPanel(messages: messages.toList(), onSend: (_) {}),
    );

    await pumpConversation();
    final scroll = tester
        .widget<SingleChildScrollView>(find.byType(SingleChildScrollView).first)
        .controller!;
    expect(scroll.position.extentAfter, 0);

    scroll.jumpTo(0);
    await tester.pump();
    messages.add(const RuleAssistantMessage(text: 'Reply', fromUser: false));
    await pumpConversation();
    expect(scroll.offset, 0);

    scroll.jumpTo(scroll.position.maxScrollExtent);
    await tester.pump();
    messages.add(const RuleAssistantMessage(text: 'Next', fromUser: false));
    await pumpConversation();
    expect(scroll.position.extentAfter, 0);
    expect(find.text('Next'), findsOneWidget);
  });
}

Future<void> _pumpPanel(
  WidgetTester tester,
  RuleAssistantPanel panel, {
  TextScaler textScale = TextScaler.noScaling,
}) async {
  await tester.pumpWidget(
    MaterialApp(
      theme: LockinTheme.dark(),
      home: Builder(
        builder: (context) => MediaQuery(
          data: MediaQuery.of(context).copyWith(textScaler: textScale),
          child: Scaffold(body: panel),
        ),
      ),
    ),
  );
  await tester.pump();
}

Finder _filledButton(String label) => find.widgetWithText(FilledButton, label);

FilledButton _sendButton(WidgetTester tester) =>
    tester.widget<FilledButton>(_filledButton('Send'));
