/// Token kinds, source spans, and diagnostics for the Lock-In Flow DSL (`.lfl`).
enum DslTokenKind {
  ident,
  string,
  intLiteral,
  floatLiteral,
  timeLiteral,
  durationMs,
  percent,
  lBrace,
  rBrace,
  lBracket,
  rBracket,
  lParen,
  rParen,
  comma,
  colon,
  slash,
  dotDot,
  op,
  comment,
  eof,
}

/// Single lexed token with exact source coordinates for parser errors and highlighting.
class DslToken {
  const DslToken({
    required this.kind,
    required this.lexeme,
    required this.offset,
    required this.length,
    required this.line,
    required this.column,
    this.intValue,
    this.doubleValue,
    this.stringValue,
  });

  final DslTokenKind kind;
  final String lexeme;
  final int offset;
  final int length;
  final int line;
  final int column;
  final int? intValue;
  final double? doubleValue;
  final String? stringValue;
}

/// Syntax or semantic diagnostic anchored to a 1-based line and column.
class FlowDslDiagnostic {
  const FlowDslDiagnostic({
    required this.line,
    required this.column,
    required this.offset,
    required this.length,
    required this.message,
    this.isWarning = false,
  });

  final int line;
  final int column;
  final int offset;
  final int length;
  final String message;
  final bool isWarning;

  @override
  String toString() => 'Line $line, Col $column: $message';
}

/// Internal exception thrown during lexing/parsing with exact token position.
class DslParseException implements Exception {
  const DslParseException(this.diagnostic);
  final FlowDslDiagnostic diagnostic;
}
