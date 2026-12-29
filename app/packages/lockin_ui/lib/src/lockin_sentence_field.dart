import 'package:flutter/material.dart';
import 'package:flutter/services.dart';

import 'colors.dart';
import 'sentence_match.dart';
import 'type.dart';

/// Inline sentence-matching field that renders the target text in grey inside
/// the box, colors typed text green or red, keeps upcoming grey text visible,
/// and reports mistakes and remaining characters below.
///
/// An extra character is red by itself. Letters after it stay green when they
/// still match the target, and the untyped tail stays grey.
///
/// The typed prefix and the grey tail are one paragraph, so a newline stays
/// on the caret. Only the prefix is in the field. The tail is paint, so it
/// cannot be deleted, copied, or pasted. One character can change at a time.
/// The external [controller] stays the prefix only.
class LockinSentenceField extends StatefulWidget {
  const LockinSentenceField({
    super.key,
    required this.target,
    this.controller,
    this.onChanged,
    this.onSubmitted,
    this.error,
    this.hint,
    this.refusePaste = true,
    this.enableInteractiveSelection = false,
    this.maxLength,
  });

  final String target;
  final TextEditingController? controller;
  final ValueChanged<String>? onChanged;
  final ValueChanged<String>? onSubmitted;
  final String? error;

  /// Shown while [target] and the typed value are both empty.
  final String? hint;

  /// When true, only a single character can be inserted or deleted, and the
  /// field has no copy or paste menu.
  final bool refusePaste;

  final bool enableInteractiveSelection;
  final int? maxLength;

  @override
  State<LockinSentenceField> createState() => _LockinSentenceFieldState();
}

class _LockinSentenceFieldState extends State<LockinSentenceField> {
  late final _MatchController _match;
  late final _KeepTail _tail;
  final FocusNode _focusNode = FocusNode();
  var _syncing = false;
  var _lastTyped = '';

  @override
  void initState() {
    super.initState();
    _match = _MatchController();
    _tail = _KeepTail(_match);
    _match.target = widget.target;
    _match.maxLength = widget.maxLength;
    _match.applyTyped(widget.controller?.text ?? '');
    _lastTyped = _match.typed;
    _match.addListener(_onMatchChanged);
    _focusNode.addListener(_onUpdate);
    widget.controller?.addListener(_onOuterChanged);
  }

  @override
  void didUpdateWidget(covariant LockinSentenceField oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (oldWidget.controller != widget.controller) {
      oldWidget.controller?.removeListener(_onOuterChanged);
      widget.controller?.addListener(_onOuterChanged);
      _syncing = true;
      _match.applyTyped(widget.controller?.text ?? '');
      _syncing = false;
      _lastTyped = _match.typed;
    }
    if (oldWidget.target != widget.target ||
        oldWidget.maxLength != widget.maxLength) {
      _match.target = widget.target;
      _match.maxLength = widget.maxLength;
      _syncing = true;
      _match.applyTyped(_match.typed);
      _syncing = false;
    }
  }

  @override
  void dispose() {
    widget.controller?.removeListener(_onOuterChanged);
    _match.removeListener(_onMatchChanged);
    _focusNode.removeListener(_onUpdate);
    _focusNode.dispose();
    _match.dispose();
    super.dispose();
  }

  void _onUpdate() {
    if (mounted) setState(() {});
  }

  void _onMatchChanged() {
    if (_syncing) return;
    final typed = _match.typed;
    final outer = widget.controller;
    if (outer != null && outer.text != typed) {
      _syncing = true;
      final caret = _match.selection.isValid
          ? _match.selection.extent.offset.clamp(0, typed.length).toInt()
          : typed.length;
      outer.value = TextEditingValue(
        text: typed,
        selection: TextSelection.collapsed(offset: caret),
      );
      _syncing = false;
    }
    if (typed != _lastTyped) {
      _lastTyped = typed;
      widget.onChanged?.call(typed);
    }
    _onUpdate();
  }

  void _onOuterChanged() {
    if (_syncing) return;
    final outer = widget.controller;
    if (outer == null || outer.text == _match.typed) return;
    _syncing = true;
    _match.applyTyped(outer.text);
    _syncing = false;
    _lastTyped = _match.typed;
    _onUpdate();
  }

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final target = widget.target;
    final typed = _match.typed;
    final multiline = target.contains('\n');
    final waiting = typed.isEmpty && target.isEmpty;

    _match.target = target;
    _match.maxLength = widget.maxLength;
    _match.ok = palette.ok;
    _match.danger = palette.danger;
    _match.muted = palette.muted;

    final baseStyle = TextStyle(
      fontFamily: 'Roboto',
      fontSize: 15,
      height: 1.45,
      letterSpacing: 0,
      color: palette.text,
    );
    final strut = StrutStyle.fromTextStyle(baseStyle, forceStrutHeight: true);
    final built = matchSentence(typed, target);
    final remaining = built.remaining(typed, target);
    final exact = target.isNotEmpty && typed == target;
    final leftLabel = switch (remaining) {
      > 1 => '$remaining chars left',
      1 => '1 char left',
      0 => '0 chars left',
      _ => '${-remaining} extra',
    };

    final problem = widget.error;
    final formatters = <TextInputFormatter>[
      if (widget.refusePaste) const _RefusePaste(),
      _tail,
    ];

    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      mainAxisSize: MainAxisSize.min,
      children: [
        GestureDetector(
          behavior: HitTestBehavior.opaque,
          onTap: () => _focusNode.requestFocus(),
          child: InputDecorator(
            isFocused: _focusNode.hasFocus,
            isEmpty: waiting,
            decoration: InputDecoration(hintText: waiting ? widget.hint : null),
            child: TextField(
              controller: _match,
              focusNode: _focusNode,
              onSubmitted: widget.onSubmitted,
              maxLines: null,
              buildCounter: (
                _, {
                required currentLength,
                required isFocused,
                maxLength,
              }) => null,
              keyboardType: multiline
                  ? TextInputType.multiline
                  : TextInputType.text,
              textInputAction: multiline
                  ? TextInputAction.newline
                  : TextInputAction.done,
              autocorrect: false,
              enableSuggestions: false,
              enableInteractiveSelection: widget.enableInteractiveSelection,
              spellCheckConfiguration: const SpellCheckConfiguration.disabled(),
              smartDashesType: SmartDashesType.disabled,
              smartQuotesType: SmartQuotesType.disabled,
              textCapitalization: TextCapitalization.none,
              inputFormatters: formatters,
              contextMenuBuilder: widget.refusePaste
                  ? (context, editableTextState) => const SizedBox.shrink()
                  : null,
              style: baseStyle,
              strutStyle: strut,
              cursorColor: palette.accent,
              decoration: const InputDecoration(
                border: InputBorder.none,
                enabledBorder: InputBorder.none,
                focusedBorder: InputBorder.none,
                errorBorder: InputBorder.none,
                focusedErrorBorder: InputBorder.none,
                disabledBorder: InputBorder.none,
                filled: false,
                isCollapsed: true,
                contentPadding: EdgeInsets.zero,
              ),
            ),
          ),
        ),
        if (!waiting) ...[
          const SizedBox(height: 6),
          Row(
            children: [
              if (built.mistakes > 0)
                Text(
                  '${built.mistakes} wrong',
                  style: LockinType.small(palette).copyWith(
                    color: palette.danger,
                    fontWeight: FontWeight.w600,
                  ),
                )
              else if (exact)
                Text(
                  'Exact match',
                  style: LockinType.small(palette)
                      .copyWith(color: palette.ok, fontWeight: FontWeight.w600),
                ),
              const Spacer(),
              Text(
                leftLabel,
                style: LockinType.small(palette).copyWith(
                  color: remaining < 0 ? palette.danger : palette.muted,
                ),
              ),
            ],
          ),
        ],
        if (problem != null) ...[
          const SizedBox(height: 6),
          Text(
            problem,
            style: LockinType.small(palette).copyWith(color: palette.danger),
          ),
        ],
      ],
    );
  }
}

class _MatchController extends TextEditingController {
  String target = '';
  String typed = '';
  int? maxLength;
  Color ok = const Color(0xFF00FF00);
  Color danger = const Color(0xFFFF0000);
  Color muted = const Color(0xFF888888);

  /// Writes [next] as the prefix. The grey tail is painted, not stored.
  void applyTyped(String next, {int? caret}) {
    final capped = _capped(next);
    final offset = (caret ?? capped.length).clamp(0, capped.length);
    value = TextEditingValue(
      text: capped,
      selection: TextSelection.collapsed(offset: offset),
    );
  }

  String _capped(String next) {
    final max = maxLength;
    if (max == null || next.length <= max) return next;
    return next.substring(0, max);
  }

  /// Accepts one inserted or deleted character. A paste, or a delete that
  /// would swallow the grey tail, is put back.
  TextEditingValue rewrite(TextEditingValue oldValue, TextEditingValue next) {
    final same = next.text == oldValue.text;
    final one = _oneCharacterEdit(oldValue.text, next.text);
    final over = maxLength != null && next.text.length > maxLength!;
    final text = same || !one || over ? oldValue.text : next.text;
    final selection = same || !one || over
        ? oldValue.selection
        : next.selection;
    return _collapsed(text, selection);
  }

  TextEditingValue _collapsed(String text, TextSelection selection) {
    final caret = selection.isValid
        ? selection.extentOffset.clamp(0, text.length)
        : text.length;
    return TextEditingValue(
      text: text,
      selection: TextSelection.collapsed(offset: caret),
      composing: TextRange.empty,
    );
  }

  @override
  set value(TextEditingValue newValue) {
    final text = _capped(newValue.text);
    typed = text;
    final caret = newValue.selection.isValid
        ? newValue.selection.extentOffset.clamp(0, text.length)
        : text.length;
    super.value = TextEditingValue(
      text: text,
      selection: TextSelection.collapsed(offset: caret),
      composing: TextRange.empty,
    );
  }

  @override
  TextSpan buildTextSpan({
    required BuildContext context,
    TextStyle? style,
    required bool withComposing,
  }) {
    final prefix = text;
    final painted = matchSentence(prefix, target);
    final tail = painted.tail(target);
    if (target.isEmpty && prefix.isEmpty) {
      return TextSpan(style: style, text: '');
    }

    final children = <InlineSpan>[];
    final buffer = StringBuffer();
    Color? runColor;
    Color? runBackground;

    void flush() {
      if (buffer.isEmpty) return;
      children.add(
        TextSpan(
          text: buffer.toString(),
          style: style?.copyWith(
            color: runColor,
            backgroundColor: runBackground,
          ),
        ),
      );
      buffer.clear();
    }

    for (var i = 0; i < prefix.length; i++) {
      final ch = prefix[i];
      final match = painted.matches(prefix, target, i);
      final color = match ? ok : danger;
      final markGap =
          !match && (painted.isExtra(i) ? _space(ch) : _gap(ch, target, i));
      final background = markGap ? danger.withValues(alpha: 0.22) : null;
      if (runColor != color || runBackground != background) {
        flush();
        runColor = color;
        runBackground = background;
      }
      buffer.write(ch);
    }
    flush();

    if (tail.isNotEmpty) {
      children.add(
        TextSpan(
          text: tail,
          style: style?.copyWith(color: muted),
        ),
      );
    }
    if (children.isEmpty) return TextSpan(style: style, text: '');
    return TextSpan(style: style, children: children);
  }
}

bool _space(String ch) => ch == ' ' || ch == '\n';

bool _gap(String ch, String target, int index) {
  if (_space(ch)) return true;
  if (index < target.length) {
    final want = target[index];
    if (_space(want)) return true;
  }
  return false;
}

class _KeepTail extends TextInputFormatter {
  const _KeepTail(this.field);

  final _MatchController field;

  @override
  TextEditingValue formatEditUpdate(
    TextEditingValue oldValue,
    TextEditingValue newValue,
  ) {
    return field.rewrite(oldValue, newValue);
  }
}

class _RefusePaste extends TextInputFormatter {
  const _RefusePaste();

  @override
  TextEditingValue formatEditUpdate(
    TextEditingValue oldValue,
    TextEditingValue newValue,
  ) {
    if (_oneCharacterEdit(oldValue.text, newValue.text)) return newValue;
    return oldValue;
  }
}

bool _oneCharacterEdit(String before, String after) {
  if ((after.length - before.length).abs() > 1) return false;
  var start = 0;
  while (start < before.length &&
      start < after.length &&
      before[start] == after[start]) {
    start += 1;
  }
  var tailBefore = before.length;
  var tailAfter = after.length;
  while (tailBefore > start &&
      tailAfter > start &&
      before[tailBefore - 1] == after[tailAfter - 1]) {
    tailBefore -= 1;
    tailAfter -= 1;
  }
  return tailBefore - start <= 1 && tailAfter - start <= 1;
}
