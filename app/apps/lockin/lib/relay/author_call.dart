import 'package:lockin_proto/lockin_proto.dart';

import 'author_link.dart';
import 'phone.dart';

/// Reuse the live session when available; otherwise own the temporary link
/// until the author call finishes.
Future<T> withAuthorTicket<T>({
  required Phone? phone,
  required String noDeviceMessage,
  required Future<T> Function(String address, List<int> ticket) call,
  Future<AuthorLink?> Function()? authorOpen,
}) async {
  if (phone != null) {
    final client = phone.client;
    final ticket = await client.issueTicket(phone.session.token);
    if (ticket.isEmpty) throw const FormatException('Author ticket was empty');
    return call(client.authorAddress(), ticket);
  }

  final link = await (authorOpen != null ? authorOpen() : AuthorLink.open());
  if (link == null) throw FormatException(noDeviceMessage);
  try {
    final ticket = await link.ticket();
    if (ticket.isEmpty) throw const FormatException('Author ticket was empty');
    return await call(link.authorAddress, ticket);
  } finally {
    await link.close();
  }
}

/// Drafts on an author channel. The relay client does not reach the drafter.
Future<DraftRuleResponse> draftSentence({
  required AuthorServiceClient author,
  required List<int> ticket,
  required String sentence,
  required List<({String id, String version})> installed,
  String currentJson = '',
  String currentDsl = '',
}) {
  return author.draftRule(
    draftRequest(
      sentence: sentence,
      installed: installed,
      currentJson: currentJson,
      currentDsl: currentDsl,
      ticket: ticket,
    ),
  );
}

Future<ClassifySubjectResponse> classifyApp({
  required AuthorServiceClient author,
  required List<int> ticket,
  required String subject,
  required String storeId,
}) {
  return author.classifySubject(
    ClassifySubjectRequest(
      subject: subject,
      kind: 'app',
      storeId: storeId,
      authorTicket: ticket,
    ),
  );
}

const _coreSurfaceIds = {
  'lockin.builtin.apps',
  'lockin.builtin.web',
  'lockin.builtin.quick_settings',
  'lockin.builtin.settings_guard',
};

/// The author rejects an empty installed list, then adds these two itself.
const _authorCore = <({String id, String version})>[
  (id: 'lockin.builtin.apps', version: '1'),
  (id: 'lockin.builtin.web', version: '1'),
];

List<({String id, String version})> authorInstalled(PolicyBundle bundle) {
  return [
    ..._authorCore,
    for (final item in bundle.extensions)
      if (item.manifest.id.isNotEmpty &&
          !_coreSurfaceIds.contains(item.manifest.id))
        (id: item.manifest.id, version: item.manifest.version),
  ];
}
