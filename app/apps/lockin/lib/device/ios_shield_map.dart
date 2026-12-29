/// Maps Lock-In selectors onto Family Controls tokens.
///
/// iOS does not let a third-party app turn an arbitrary bundle id into a shield.
/// Catalog [iosBundleIds] label a token after the user picks the app.
class IosTokenRecord {
  const IosTokenRecord({
    required this.selector,
    required this.bundleId,
    required this.token,
    this.displayName = '',
  });

  final String selector;
  final String bundleId;
  final String token;
  final String displayName;
}

Set<String> iosShieldTokens({
  required List<IosTokenRecord> records,
  required List<String> blocked,
  required Map<String, List<String>> catalog,
}) {
  final wanted = {...blocked};
  for (final entry in catalog.entries) {
    if (wanted.contains(entry.key)) {
      wanted.addAll(entry.value);
    }
  }
  final out = <String>{};
  for (final record in records) {
    final hit =
        wanted.contains(record.selector) ||
        wanted.contains(record.bundleId) ||
        (record.displayName.isNotEmpty && wanted.contains(record.displayName));
    if (hit && record.token.isNotEmpty) out.add(record.token);
  }
  return out;
}
