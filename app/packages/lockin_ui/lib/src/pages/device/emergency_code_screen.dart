import 'package:flutter/material.dart';
import 'package:flutter/services.dart';

import '../../colors.dart';
import '../../lockin_button.dart';
import '../../lockin_list.dart';
import '../../lockin_scaffold.dart';
import '../../notice_banner.dart';
import '../../type.dart';

/// Shows a relay code an admin has to sign. Nothing here changes the level.
class EmergencyCodeScreen extends StatelessWidget {
  const EmergencyCodeScreen({
    super.key,
    this.code,
    this.fault,
    this.onBack,
    this.onRequest,
  });

  final String? code;
  final String? fault;
  final VoidCallback? onBack;
  final VoidCallback? onRequest;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final shown = code;
    final problem = fault;
    final hasCode = shown != null && shown.isNotEmpty;
    return LockinScaffold(
      title: 'Emergency Code',
      onBack: onBack,
      footer: hasCode
          ? null
          : SizedBox(
              width: double.infinity,
              child: LockinButton(
                label: 'Request a code',
                onPressed: onRequest,
              ),
            ),
      body: LockinList(
        children: [
          Text(
            hasCode
                ? 'Give this code to an admin. They sign it on their side.'
                : 'Ask the relay for a one-time code. An admin signs it. '
                      'This phone cannot use it to change the level.',
            style: LockinType.body(palette),
          ),
          if (hasCode) ...[
            _CodeCells(code: shown, length: shown.length.clamp(4, 8)),
            SizedBox(
              width: double.infinity,
              child: LockinButton(
                label: 'Copy code',
                kind: LockinButtonKind.secondary,
                icon: Icons.copy_rounded,
                onPressed: () => Clipboard.setData(ClipboardData(text: shown)),
              ),
            ),
            Text(
              'This phone cannot use the code to change the level.',
              style: LockinType.small(palette),
            ),
          ],
          if (problem != null)
            NoticeBanner(message: problem, tone: NoticeTone.warning),
          const NoticeBanner(
            message: 'A buddy, a passphrase, and Turn off protection cannot sign it.',
          ),
        ],
      ),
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
                border: Border.all(color: palette.line),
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
