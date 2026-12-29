import 'package:flutter/material.dart';
import 'package:flutter/services.dart';

import '../../colors.dart';
import '../../icon_badge.dart';
import '../../lockin_button.dart';
import '../../lockin_card.dart';
import '../../lockin_pill.dart';
import '../../notice_banner.dart';
import '../../type.dart';

/// Displays a Crockford Base32 recovery key (no QR code) with copy and save confirmation.
class RecoveryKeySheet extends StatefulWidget {
  const RecoveryKeySheet({
    super.key,
    required this.recoveryKey,
    this.alreadySaved = false,
    this.busy = false,
    this.fault,
    this.onConfirmSaved,
    this.onRotate,
    this.onClose,
  });

  final String recoveryKey;
  final bool alreadySaved;
  final bool busy;
  final String? fault;
  final VoidCallback? onConfirmSaved;
  final VoidCallback? onRotate;
  final VoidCallback? onClose;

  @override
  State<RecoveryKeySheet> createState() => _RecoveryKeySheetState();
}

class _RecoveryKeySheetState extends State<RecoveryKeySheet> {
  bool _copied = false;

  Future<void> _copy() async {
    await Clipboard.setData(ClipboardData(text: widget.recoveryKey));
    if (!mounted) return;
    setState(() => _copied = true);
  }

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final problem = widget.fault;
    return DecoratedBox(
      decoration: BoxDecoration(
        color: palette.surface,
        borderRadius: const BorderRadius.vertical(top: Radius.circular(24)),
        border: Border(top: BorderSide(color: palette.line)),
      ),
      child: SafeArea(
        top: false,
        child: SingleChildScrollView(
          padding: const EdgeInsets.fromLTRB(20, 16, 20, 24),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            mainAxisSize: MainAxisSize.min,
            children: [
              Center(
                child: Container(
                  width: 36,
                  height: 4,
                  decoration: BoxDecoration(
                    color: palette.line,
                    borderRadius: BorderRadius.circular(2),
                  ),
                ),
              ),
              const SizedBox(height: 16),
              Row(
                children: [
                  const IconBadge(
                    icon: Icons.key_rounded,
                    tone: LockinTone.accent,
                    tinted: true,
                    size: 40,
                  ),
                  const SizedBox(width: 12),
                  Expanded(
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: [
                        Text('Recovery Key', style: LockinType.title(palette)),
                        const SizedBox(height: 2),
                        Text(
                          'Store this Base32 key in a password manager or safe place.',
                          style: LockinType.small(palette),
                        ),
                      ],
                    ),
                  ),
                  if (widget.alreadySaved)
                    const LockinPill(
                      label: 'Saved',
                      tone: LockinTone.ok,
                      dot: true,
                    ),
                ],
              ),
              const SizedBox(height: 16),
              if (problem != null && problem.isNotEmpty) ...[
                NoticeBanner(message: problem, tone: NoticeTone.warning),
                const SizedBox(height: 12),
              ],
              LockinCard(
                padding: const EdgeInsets.all(16),
                borderColor: palette.accent.withValues(alpha: 0.45),
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.stretch,
                  children: [
                    Row(
                      children: [
                        Text(
                          'BASE32 RECOVERY KEY',
                          style: LockinType.caption(palette),
                        ),
                        const Spacer(),
                        if (_copied)
                          const LockinPill(
                            label: 'Copied',
                            tone: LockinTone.ok,
                            dot: true,
                          ),
                      ],
                    ),
                    const SizedBox(height: 10),
                    SelectableText(
                      widget.recoveryKey,
                      style: LockinType.title(palette).copyWith(
                        fontFamily: 'Roboto',
                        fontFeatures: const [FontFeature.tabularFigures()],
                        fontSize: 15,
                        height: 1.5,
                        letterSpacing: 0.7,
                      ),
                    ),
                  ],
                ),
              ),
              const SizedBox(height: 12),
              const NoticeBanner(
                message: 'This key is shown only when generated. Lock-In cannot recover it for you—anyone with this key can restore your encrypted rules and profile on a new device.',
              ),
              const SizedBox(height: 16),
              Row(
                children: [
                  Expanded(
                    child: LockinButton(
                      label: _copied ? 'Copied' : 'Copy Key',
                      icon: _copied ? Icons.check_rounded : Icons.copy_rounded,
                      kind: LockinButtonKind.secondary,
                      onPressed: widget.busy ? null : _copy,
                    ),
                  ),
                  if (widget.onConfirmSaved != null) ...[
                    const SizedBox(width: 10),
                    Expanded(
                      child: LockinButton(
                        label: widget.busy ? 'Saving…' : 'Mark Saved',
                        icon: Icons.verified_user_outlined,
                        onPressed: widget.busy ? null : widget.onConfirmSaved,
                      ),
                    ),
                  ],
                ],
              ),
              if (widget.onRotate != null) ...[
                const SizedBox(height: 10),
                LockinButton(
                  label: 'Generate New Key (Invalidates Old)',
                  icon: Icons.refresh_rounded,
                  kind: LockinButtonKind.quiet,
                  onPressed: widget.busy ? null : widget.onRotate,
                ),
              ],
              if (widget.onClose != null && widget.onConfirmSaved == null) ...[
                const SizedBox(height: 10),
                LockinButton(label: 'Done', onPressed: widget.onClose),
              ],
            ],
          ),
        ),
      ),
    );
  }
}
