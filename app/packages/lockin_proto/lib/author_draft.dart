import 'src/gen/lockin/author/v1/author.pb.dart';

DraftRuleRequest redditBlockRequest(List<int> ticket) {
  return draftRequest(
    sentence: 'Block Reddit.',
    installed: const [(id: 'example.companion.habits', version: '1')],
    ticket: ticket,
  );
}

/// The author's InstalledExtension, not the policy bundle's.
DraftRuleRequest draftRequest({
  required String sentence,
  required List<({String id, String version})> installed,
  String currentJson = '',
  String currentDsl = '',
  required List<int> ticket,
}) {
  return DraftRuleRequest(
    sentence: sentence,
    installed: [
      for (final item in installed)
        InstalledExtension(id: item.id, version: item.version),
    ],
    currentJson: currentJson,
    currentDsl: currentDsl,
    authorTicket: ticket,
  );
}
