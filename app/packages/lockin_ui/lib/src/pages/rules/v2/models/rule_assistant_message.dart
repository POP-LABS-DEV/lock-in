/// A message shown in the rule editor's assistant conversation.
final class RuleAssistantMessage {
  const RuleAssistantMessage({required this.text, required this.fromUser});

  final String text;
  final bool fromUser;
}
