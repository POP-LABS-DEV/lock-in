/// One selector a user pack adds to the rule editor.
///
/// Empty [choices] is a text field. The placeholder is the spec's key example.
class PackField {
  const PackField({
    required this.extensionId,
    required this.title,
    required this.kind,
    this.placeholder = '',
    this.choices = const [],
  });

  final String extensionId;
  final String title;
  final String kind;
  final String placeholder;

  /// Key then label. Empty means the editor shows a text field.
  final List<({String key, String label})> choices;

  String get id => '$extensionId/$kind';
}
