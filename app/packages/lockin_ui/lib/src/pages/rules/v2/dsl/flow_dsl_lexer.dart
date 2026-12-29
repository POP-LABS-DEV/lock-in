import 'flow_dsl_token.dart';

/// Deterministic single-pass tokenizer for Lock-In Flow DSL (`.lfl`).
abstract final class FlowDslLexer {
  static List<DslToken> tokenize(String input, {bool includeComments = false}) {
    final tokens = <DslToken>[];
    final len = input.length;
    var i = 0;
    var line = 1;
    var col = 1;

    while (i < len) {
      final code = input.codeUnitAt(i);
      if (code == 0x20 || code == 0x09 || code == 0x0D) {
        i++;
        col++;
        continue;
      }
      if (code == 0x0A) {
        i++;
        line++;
        col = 1;
        continue;
      }
      // Line comment: // or #
      if ((code == 0x2F && i + 1 < len && input.codeUnitAt(i + 1) == 0x2F) ||
          code == 0x23) {
        final start = i;
        final startCol = col;
        while (i < len && input.codeUnitAt(i) != 0x0A) {
          i++;
          col++;
        }
        if (includeComments) {
          tokens.add(
            DslToken(
              kind: DslTokenKind.comment,
              lexeme: input.substring(start, i),
              offset: start,
              length: i - start,
              line: line,
              column: startCol,
            ),
          );
        }
        continue;
      }

      final start = i;
      final startLine = line;
      final startCol = col;

      switch (code) {
        case 0x7B: // {
          tokens.add(
            _punct(DslTokenKind.lBrace, '{', start, startLine, startCol),
          );
          i++;
          col++;
        case 0x7D: // }
          tokens.add(
            _punct(DslTokenKind.rBrace, '}', start, startLine, startCol),
          );
          i++;
          col++;
        case 0x5B: // [
          tokens.add(
            _punct(DslTokenKind.lBracket, '[', start, startLine, startCol),
          );
          i++;
          col++;
        case 0x5D: // ]
          tokens.add(
            _punct(DslTokenKind.rBracket, ']', start, startLine, startCol),
          );
          i++;
          col++;
        case 0x28: // (
          tokens.add(
            _punct(DslTokenKind.lParen, '(', start, startLine, startCol),
          );
          i++;
          col++;
        case 0x29: // )
          tokens.add(
            _punct(DslTokenKind.rParen, ')', start, startLine, startCol),
          );
          i++;
          col++;
        case 0x2C: // ,
          tokens.add(
            _punct(DslTokenKind.comma, ',', start, startLine, startCol),
          );
          i++;
          col++;
        case 0x3A: // :
          tokens.add(
            _punct(DslTokenKind.colon, ':', start, startLine, startCol),
          );
          i++;
          col++;
        case 0x2F: // /
          tokens.add(
            _punct(DslTokenKind.slash, '/', start, startLine, startCol),
          );
          i++;
          col++;
        case 0x2E when i + 1 < len && input.codeUnitAt(i + 1) == 0x2E: // ..
          tokens.add(
            DslToken(
              kind: DslTokenKind.dotDot,
              lexeme: '..',
              offset: start,
              length: 2,
              line: startLine,
              column: startCol,
            ),
          );
          i += 2;
          col += 2;
        case 0x21 || 0x3D || 0x3C || 0x3E: // ! = < >
          if (i + 1 < len && input.codeUnitAt(i + 1) == 0x3D) {
            final lex = input.substring(i, i + 2);
            tokens.add(
              DslToken(
                kind: DslTokenKind.op,
                lexeme: lex,
                offset: start,
                length: 2,
                line: startLine,
                column: startCol,
              ),
            );
            i += 2;
            col += 2;
          } else {
            final lex = input[i];
            tokens.add(
              DslToken(
                kind: DslTokenKind.op,
                lexeme: lex,
                offset: start,
                length: 1,
                line: startLine,
                column: startCol,
              ),
            );
            i++;
            col++;
          }
        case 0x26 when i + 1 < len && input.codeUnitAt(i + 1) == 0x26: // &&
          tokens.add(
            DslToken(
              kind: DslTokenKind.ident,
              lexeme: 'and',
              offset: start,
              length: 2,
              line: startLine,
              column: startCol,
            ),
          );
          i += 2;
          col += 2;
        case 0x7C when i + 1 < len && input.codeUnitAt(i + 1) == 0x7C: // ||
          tokens.add(
            DslToken(
              kind: DslTokenKind.ident,
              lexeme: 'or',
              offset: start,
              length: 2,
              line: startLine,
              column: startCol,
            ),
          );
          i += 2;
          col += 2;
        case 0x22: // "
          final strRes = _lexString(input, i, startLine, startCol);
          tokens.add(strRes.token);
          i = strRes.nextIndex;
          col = strRes.nextCol;
        default:
          if (_isDigit(code) ||
              (code == 0x2D &&
                  i + 1 < len &&
                  _isDigit(input.codeUnitAt(i + 1)))) {
            final numRes = _lexNumberOrTime(input, i, startLine, startCol);
            tokens.add(numRes.token);
            col += numRes.nextIndex - i;
            i = numRes.nextIndex;
          } else if (_isIdentStart(code)) {
            while (i < len && _isIdentPart(input.codeUnitAt(i))) {
              i++;
            }
            final word = input.substring(start, i);
            tokens.add(
              DslToken(
                kind: DslTokenKind.ident,
                lexeme: word,
                offset: start,
                length: i - start,
                line: startLine,
                column: startCol,
              ),
            );
            col += i - start;
          } else {
            throw DslParseException(
              FlowDslDiagnostic(
                line: startLine,
                column: startCol,
                offset: start,
                length: 1,
                message: "Unexpected character '${input[i]}'",
              ),
            );
          }
      }
    }

    tokens.add(
      DslToken(
        kind: DslTokenKind.eof,
        lexeme: '',
        offset: len,
        length: 0,
        line: line,
        column: col,
      ),
    );
    return tokens;
  }

  static DslToken _punct(
    DslTokenKind kind,
    String ch,
    int offset,
    int line,
    int col,
  ) => DslToken(
    kind: kind,
    lexeme: ch,
    offset: offset,
    length: 1,
    line: line,
    column: col,
  );

  static ({DslToken token, int nextIndex, int nextCol}) _lexString(
    String input,
    int start,
    int line,
    int startCol,
  ) {
    final buf = StringBuffer();
    var i = start + 1;
    var col = startCol + 1;
    while (i < input.length) {
      final ch = input[i];
      if (ch == '"') {
        final next = i + 1;
        return (
          token: DslToken(
            kind: DslTokenKind.string,
            lexeme: input.substring(start, next),
            offset: start,
            length: next - start,
            line: line,
            column: startCol,
            stringValue: buf.toString(),
          ),
          nextIndex: next,
          nextCol: col + 1,
        );
      }
      if (ch == '\n') {
        throw DslParseException(
          FlowDslDiagnostic(
            line: line,
            column: startCol,
            offset: start,
            length: i - start,
            message: 'Unterminated string literal',
          ),
        );
      }
      if (ch == '\\') {
        i++;
        col++;
        if (i >= input.length) {
          throw DslParseException(
            FlowDslDiagnostic(
              line: line,
              column: col,
              offset: start,
              length: i - start,
              message: 'Unterminated escape sequence',
            ),
          );
        }
        final esc = input[i];
        buf.write(switch (esc) {
          '"' => '"',
          '\\' => '\\',
          'n' => '\n',
          't' => '\t',
          'r' => '\r',
          _ => esc,
        });
        i++;
        col++;
      } else {
        buf.write(ch);
        i++;
        col++;
      }
    }
    throw DslParseException(
      FlowDslDiagnostic(
        line: line,
        column: startCol,
        offset: start,
        length: input.length - start,
        message: 'Unterminated string literal',
      ),
    );
  }

  static ({DslToken token, int nextIndex}) _lexNumberOrTime(
    String input,
    int start,
    int line,
    int col,
  ) {
    final len = input.length;
    var i = start;
    if (input.codeUnitAt(i) == 0x2D) i++;
    final digitsStart = i;
    while (i < len && _isDigit(input.codeUnitAt(i))) {
      i++;
    }
    // Check HH:MM time literal
    if (start == digitsStart &&
        i < len &&
        input.codeUnitAt(i) == 0x3A &&
        i + 2 < len &&
        _isDigit(input.codeUnitAt(i + 1)) &&
        _isDigit(input.codeUnitAt(i + 2))) {
      final hour = int.tryParse(input.substring(start, i)) ?? -1;
      final minute = int.tryParse(input.substring(i + 1, i + 3)) ?? -1;
      final end = i + 3;
      final total = hour * 60 + minute;
      if (hour < 0 ||
          minute < 0 ||
          minute >= 60 ||
          total > 1440 ||
          (hour == 24 && minute != 0)) {
        throw DslParseException(
          FlowDslDiagnostic(
            line: line,
            column: col,
            offset: start,
            length: end - start,
            message: 'Time out of range: ${input.substring(start, end)}',
          ),
        );
      }
      return (
        token: DslToken(
          kind: DslTokenKind.timeLiteral,
          lexeme: input.substring(start, end),
          offset: start,
          length: end - start,
          line: line,
          column: col,
          intValue: total,
        ),
        nextIndex: end,
      );
    }

    // Float literal (not `..`)
    if (i < len &&
        input.codeUnitAt(i) == 0x2E &&
        i + 1 < len &&
        _isDigit(input.codeUnitAt(i + 1))) {
      i++;
      while (i < len && _isDigit(input.codeUnitAt(i))) {
        i++;
      }
      final lex = input.substring(start, i);
      final parsed = double.tryParse(lex);
      if (parsed == null) {
        throw DslParseException(
          FlowDslDiagnostic(
            line: line,
            column: col,
            offset: start,
            length: i - start,
            message: 'Invalid number: $lex',
          ),
        );
      }
      return (
        token: DslToken(
          kind: DslTokenKind.floatLiteral,
          lexeme: lex,
          offset: start,
          length: i - start,
          line: line,
          column: col,
          doubleValue: parsed,
        ),
        nextIndex: i,
      );
    }

    final numVal = int.tryParse(input.substring(start, i));
    if (numVal == null) {
      throw DslParseException(
        FlowDslDiagnostic(
          line: line,
          column: col,
          offset: start,
          length: i - start,
          message: 'Invalid integer',
        ),
      );
    }

    if (i < len && input.codeUnitAt(i) == 0x25) {
      final end = i + 1;
      return (
        token: DslToken(
          kind: DslTokenKind.percent,
          lexeme: input.substring(start, end),
          offset: start,
          length: end - start,
          line: line,
          column: col,
          intValue: numVal,
        ),
        nextIndex: end,
      );
    }
    if (i + 1 < len &&
        input.substring(i, i + 2) == 'ms' &&
        (i + 2 >= len || !_isIdentCont(input.codeUnitAt(i + 2)))) {
      final end = i + 2;
      return (
        token: DslToken(
          kind: DslTokenKind.durationMs,
          lexeme: input.substring(start, end),
          offset: start,
          length: end - start,
          line: line,
          column: col,
          intValue: numVal,
        ),
        nextIndex: end,
      );
    }
    if (i < len && (i + 1 >= len || !_isIdentCont(input.codeUnitAt(i + 1)))) {
      final unit = input[i];
      final mult = switch (unit) {
        's' => 1000,
        'm' => 60000,
        'h' => 3600000,
        'd' => 86400000,
        _ => 0,
      };
      if (mult > 0) {
        final end = i + 1;
        return (
          token: DslToken(
            kind: DslTokenKind.durationMs,
            lexeme: input.substring(start, end),
            offset: start,
            length: end - start,
            line: line,
            column: col,
            intValue: numVal * mult,
          ),
          nextIndex: end,
        );
      }
    }

    return (
      token: DslToken(
        kind: DslTokenKind.intLiteral,
        lexeme: input.substring(start, i),
        offset: start,
        length: i - start,
        line: line,
        column: col,
        intValue: numVal,
      ),
      nextIndex: i,
    );
  }

  static bool _isDigit(int c) => c >= 0x30 && c <= 0x39;
  static bool _isIdentStart(int c) =>
      (c >= 0x41 && c <= 0x5A) || (c >= 0x61 && c <= 0x7A) || c == 0x5F;
  static bool _isIdentCont(int c) => _isIdentStart(c) || _isDigit(c);
  static bool _isIdentPart(int c) => _isIdentCont(c) || c == 0x2D;
}
