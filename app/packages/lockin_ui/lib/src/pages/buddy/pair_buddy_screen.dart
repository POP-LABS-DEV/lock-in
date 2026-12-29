import 'package:flutter/material.dart';
import 'package:flutter/services.dart';

import '../../check_row.dart';
import '../../colors.dart';
import '../../lockin_button.dart';
import '../../lockin_card.dart';
import '../../lockin_list.dart';
import '../../lockin_scaffold.dart';
import '../../person_row.dart';
import '../../section_label.dart';
import '../../type.dart';

class PairBuddyScreen extends StatelessWidget {
  const PairBuddyScreen({
    super.key,
    this.onBack,
    this.onLink,
    required this.partnerName,
    required this.code,
    this.codeLength = 6,
    this.instruction,
    this.partnerStatus,
    this.partnerTrailing = 'Found',
    this.linkLabel,
    this.entryController,
    this.fault,
    this.safetyDigits,
    this.safetyVerified = false,
    this.onSafetyMatch,
    this.onSafetyDiffer,
  });

  final VoidCallback? onBack;
  final VoidCallback? onLink;
  final String partnerName;
  final String code;
  final int codeLength;
  final String? instruction;
  final String? partnerStatus;
  final String partnerTrailing;
  final String? linkLabel;
  final TextEditingController? entryController;
  final String? fault;
  final String? safetyDigits;
  final bool safetyVerified;
  final VoidCallback? onSafetyMatch;
  final VoidCallback? onSafetyDiffer;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final trimmed = partnerName.trim();
    final name = trimmed.isEmpty ? 'Your buddy' : trimmed;
    final entry = entryController;
    final problem = fault;
    return LockinScaffold(
      title: 'Add a buddy',
      onBack: onBack,
      footer: SizedBox(
        width: double.infinity,
        child: LockinButton(
          label:
              linkLabel ?? (trimmed.isEmpty ? 'Link buddy' : 'Link $trimmed'),
          onPressed: onLink,
        ),
      ),
      body: LockinList(
        children: [
          Text(
            instruction ??
                'Share this code, or enter the code from their phone.',
            style: LockinType.body(palette),
          ),
          _CodeCells(code: code, length: codeLength),
          Text(
            'Codes work once. Restarting the app kills this one.',
            textAlign: TextAlign.center,
            style: LockinType.small(palette),
          ),
          if (entry != null) SixDigitCodeField(controller: entry),
          if (problem != null) Text(problem, style: LockinType.small(palette)),
          if (entry == null || entry.text.trim().isNotEmpty)
            PersonRow(
              initial: trimmed.isEmpty ? '?' : trimmed[0].toUpperCase(),
              name: name,
              status:
                  partnerStatus ??
                  (trimmed.isEmpty
                      ? 'Waiting for code match'
                      : "Code matches $trimmed's phone"),
              trailing: partnerTrailing,
            ),
          if (safetyDigits != null) ...[
            SectionLabel(text: 'Safety number'),
            Text(
              safetyDigits!,
              textAlign: TextAlign.center,
              style: LockinType.numeral(palette),
            ),
            Text(
              safetyVerified ? 'Numbers match' : 'Not verified on this phone',
              textAlign: TextAlign.center,
              style: LockinType.small(palette),
            ),
            if (onSafetyMatch != null || onSafetyDiffer != null)
              Row(
                children: [
                  Expanded(
                    child: LockinButton(
                      label: 'Numbers match',
                      onPressed: onSafetyMatch,
                    ),
                  ),
                  const SizedBox(width: 8),
                  Expanded(
                    child: LockinButton(
                      label: 'Numbers differ',
                      kind: LockinButtonKind.secondary,
                      onPressed: onSafetyDiffer,
                    ),
                  ),
                ],
              ),
          ],
          SectionLabel(text: '$name will see'),
          const LockinCard(
            padding: EdgeInsets.symmetric(horizontal: 16, vertical: 4),
            child: Column(
              children: [
                CheckRow(
                  title: 'Which rules are on',
                  subtitle: 'On or off, and when that changes.',
                ),
                Divider(),
                CheckRow(
                  title: 'When something is blocked',
                  subtitle: 'The time, and which rule held.',
                ),
                Divider(),
                CheckRow(
                  title: 'Unlock requests',
                  subtitle: 'The rule, how long, and your reason.',
                ),
              ],
            ),
          ),
          SectionLabel(text: '$name will not see'),
          const LockinCard(
            padding: EdgeInsets.symmetric(horizontal: 16, vertical: 4),
            child: Column(
              children: [
                _HiddenRow(
                  title: 'Browsing and searches',
                  subtitle: 'Sites and searches stay on this phone.',
                ),
                Divider(),
                _HiddenRow(
                  title: 'Messages',
                  subtitle: 'Nothing you send or get.',
                ),
                Divider(),
                _HiddenRow(
                  title: 'Your screen',
                  subtitle: 'No screenshots, no live view.',
                ),
              ],
            ),
          ),
        ],
      ),
    );
  }
}

/// Six decimal digits, shown as `000 000`. [controller] stores digits only.
String formatSixDigits(String raw) {
  final digits = raw.replaceAll(RegExp(r'[^0-9]'), '');
  final clipped = digits.length > 6 ? digits.substring(0, 6) : digits;
  if (clipped.length <= 3) return clipped;
  return '${clipped.substring(0, 3)} ${clipped.substring(3)}';
}

class SixDigitCodeField extends StatefulWidget {
  const SixDigitCodeField({
    super.key,
    required this.controller,
    this.hint = 'Their code',
  });

  final TextEditingController controller;
  final String hint;

  @override
  State<SixDigitCodeField> createState() => _SixDigitCodeFieldState();
}

class _SixDigitCodeFieldState extends State<SixDigitCodeField> {
  late final TextEditingController _shown;

  @override
  void initState() {
    super.initState();
    _shown = TextEditingController(
      text: formatSixDigits(widget.controller.text),
    );
    _shown.addListener(_publish);
  }

  @override
  void dispose() {
    _shown.removeListener(_publish);
    _shown.dispose();
    super.dispose();
  }

  void _publish() {
    final digits = _shown.text.replaceAll(RegExp(r'[^0-9]'), '');
    if (widget.controller.text == digits) return;
    widget.controller.value = TextEditingValue(
      text: digits,
      selection: TextSelection.collapsed(offset: digits.length),
    );
  }

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    return TextField(
      controller: _shown,
      keyboardType: TextInputType.number,
      textAlign: TextAlign.center,
      inputFormatters: const [_SixDigitFormatter()],
      style: LockinType.numeral(palette),
      cursorColor: palette.accent,
      decoration: InputDecoration(
        hintText: widget.hint,
        hintStyle: LockinType.body(palette),
      ),
    );
  }
}

class _SixDigitFormatter extends TextInputFormatter {
  const _SixDigitFormatter();

  @override
  TextEditingValue formatEditUpdate(
    TextEditingValue oldValue,
    TextEditingValue next,
  ) {
    final shown = formatSixDigits(next.text);
    return TextEditingValue(
      text: shown,
      selection: TextSelection.collapsed(offset: shown.length),
    );
  }
}

class _CodeCells extends StatelessWidget {
  const _CodeCells({required this.code, required this.length});

  final String code;
  final int length;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    return Row(
      children: [
        for (var i = 0; i < length; i++) ...[
          if (i > 0) SizedBox(width: i == length ~/ 2 ? 18 : 8),
          Expanded(
            child: Container(
              height: 60,
              alignment: Alignment.center,
              decoration: BoxDecoration(
                color: palette.surface,
                borderRadius: BorderRadius.circular(LockinRadius.control),
                border: Border.all(
                  color: i < code.length
                      ? palette.line
                      : palette.accent.withValues(alpha: 0.7),
                ),
              ),
              child: Text(
                i < code.length ? code[i] : '',
                style: LockinType.numeral(palette),
              ),
            ),
          ),
        ],
      ],
    );
  }
}

class _HiddenRow extends StatelessWidget {
  const _HiddenRow({required this.title, required this.subtitle});

  final String title;
  final String subtitle;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    return Padding(
      padding: const EdgeInsets.symmetric(vertical: 12),
      child: Row(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Container(
            width: 22,
            height: 22,
            margin: const EdgeInsets.only(top: 1),
            alignment: Alignment.center,
            decoration: BoxDecoration(
              color: palette.surfaceHigh,
              shape: BoxShape.circle,
            ),
            child: Icon(Icons.close_rounded, size: 14, color: palette.muted),
          ),
          const SizedBox(width: LockinSpace.md),
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(title, style: LockinType.title(palette)),
                const SizedBox(height: 2),
                Text(subtitle, style: LockinType.body(palette)),
              ],
            ),
          ),
        ],
      ),
    );
  }
}
