import 'package:flutter/material.dart';

import '../../../../colors.dart';
import 'flow_dsl_lexer.dart';
import 'flow_dsl_token.dart';

const _structuralKeywords = <String>{
  'flow',
  'rule',
  'detect',
  'when',
  'then',
  'escalate',
  'explanation',
  'clear_when',
};

const _logicKeywords = <String>{
  'and',
  'or',
  'not',
  'all',
  'any',
  'for',
  'as',
  'to',
  'ext',
  'surfaces',
  'attempt',
};

const _actionKeywords = <String>{
  'block',
  'close',
  'suspend',
  'redirect',
  'alarm',
  'pause',
  'stop_media',
  'hide_surface',
  'why_prompt',
  'delay',
  'display_filter',
  'ping',
  'notify_buddy',
  'detected',
};

const _boolLiterals = <String>{
  'true',
  'false',
  'while_triggered',
  'rest_of_day',
  'until_cleared',
  'every_app',
  'weekdays',
  'weekends',
};

/// Syntax-highlighting [TextEditingController] for Lock-In Flow DSL (`.lfl`).
class FlowDslEditingController extends TextEditingController {
  FlowDslEditingController({
    super.text,
    List<FlowDslDiagnostic>? initialDiagnostics,
  }) : _diagnostics = initialDiagnostics ?? const [];

  List<FlowDslDiagnostic> _diagnostics;

  List<FlowDslDiagnostic> get diagnostics => _diagnostics;

  set diagnostics(List<FlowDslDiagnostic> next) {
    _diagnostics = next;
    notifyListeners();
  }

  @override
  TextSpan buildTextSpan({
    required BuildContext context,
    TextStyle? style,
    required bool withComposing,
  }) {
    final palette = LockinPalette.of(context);
    final base = style ?? TextStyle(color: palette.text);
    final source = text;
    if (source.isEmpty) return TextSpan(style: base, text: '');

    List<DslToken> tokens;
    try {
      tokens = FlowDslLexer.tokenize(source, includeComments: true);
    } on DslParseException catch (e) {
      // Fallback: render cleanly with red underline at the offending token.
      return _fallbackHighlight(source, base, palette, e.diagnostic);
    }

    final errorRanges = <({int start, int end})>[
      for (final d in _diagnostics)
        if (!d.isWarning)
          (
            start: d.offset.clamp(0, source.length),
            end: (d.offset + d.length).clamp(0, source.length),
          ),
    ];

    final spans = <InlineSpan>[];
    var cursor = 0;
    for (final tok in tokens) {
      if (tok.kind == DslTokenKind.eof) break;
      final start = tok.offset.clamp(0, source.length);
      final end = (tok.offset + tok.length).clamp(start, source.length);
      if (start > cursor) {
        spans.add(TextSpan(text: source.substring(cursor, start), style: base));
      }
      final hasErr = errorRanges.any((r) => start < r.end && end > r.start);
      var tokStyle = _styleFor(tok, base, palette);
      if (hasErr) {
        tokStyle = tokStyle.copyWith(
          decoration: TextDecoration.underline,
          decorationStyle: TextDecorationStyle.wavy,
          decorationColor: palette.danger,
          decorationThickness: 1.8,
        );
      }
      spans.add(TextSpan(text: source.substring(start, end), style: tokStyle));
      cursor = end;
    }
    if (cursor < source.length) {
      spans.add(TextSpan(text: source.substring(cursor), style: base));
    }
    return TextSpan(style: base, children: spans);
  }

  TextStyle _styleFor(DslToken tok, TextStyle base, LockinPalette palette) {
    switch (tok.kind) {
      case DslTokenKind.comment:
        return base.copyWith(color: palette.faint, fontStyle: FontStyle.italic);
      case DslTokenKind.string:
        return base.copyWith(color: palette.ok);
      case DslTokenKind.intLiteral:
      case DslTokenKind.floatLiteral:
      case DslTokenKind.timeLiteral:
      case DslTokenKind.durationMs:
      case DslTokenKind.percent:
        return base.copyWith(color: palette.info, fontWeight: FontWeight.w600);
      case DslTokenKind.ident:
        final low = tok.lexeme.toLowerCase();
        if (_structuralKeywords.contains(low)) {
          return base.copyWith(
            color: palette.accent,
            fontWeight: FontWeight.w700,
          );
        }
        if (_actionKeywords.contains(low)) {
          return base.copyWith(
            color: palette.danger,
            fontWeight: FontWeight.w600,
          );
        }
        if (_logicKeywords.contains(low)) {
          return base.copyWith(
            color: palette.accent,
            fontWeight: FontWeight.w600,
          );
        }
        if (_boolLiterals.contains(low)) {
          return base.copyWith(
            color: palette.info,
            fontWeight: FontWeight.w600,
          );
        }
        return base.copyWith(color: palette.text);
      case DslTokenKind.lBrace:
      case DslTokenKind.rBrace:
      case DslTokenKind.lBracket:
      case DslTokenKind.rBracket:
      case DslTokenKind.lParen:
      case DslTokenKind.rParen:
      case DslTokenKind.comma:
      case DslTokenKind.colon:
      case DslTokenKind.slash:
      case DslTokenKind.dotDot:
      case DslTokenKind.op:
        return base.copyWith(color: palette.muted);
      case DslTokenKind.eof:
        return base;
    }
  }

  TextSpan _fallbackHighlight(
    String source,
    TextStyle base,
    LockinPalette palette,
    FlowDslDiagnostic err,
  ) {
    final start = err.offset.clamp(0, source.length);
    final end = (err.offset + err.length).clamp(start, source.length);
    return TextSpan(
      style: base,
      children: [
        if (start > 0) TextSpan(text: source.substring(0, start)),
        if (end > start)
          TextSpan(
            text: source.substring(start, end),
            style: base.copyWith(
              color: palette.danger,
              decoration: TextDecoration.underline,
              decorationStyle: TextDecorationStyle.wavy,
              decorationColor: palette.danger,
            ),
          ),
        if (end < source.length) TextSpan(text: source.substring(end)),
      ],
    );
  }
}
