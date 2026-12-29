import 'package:flutter/material.dart';

import '../../colors.dart';
import '../../components/grouped_check_list.dart';
import '../../icon_badge.dart';
import '../../lockin_button.dart';
import '../../lockin_card.dart';
import '../../lockin_group.dart';
import '../../lockin_list.dart';
import '../../lockin_scaffold.dart';
import '../../notice_banner.dart';
import '../../lockin_secret_field.dart';
import '../../lockin_switch.dart';
import '../../lockin_text_field.dart';
import '../../section_label.dart';
import '../../segmented_choice.dart';
import '../../type.dart';
import '../../value_picker.dart';
import 'device_protection_screen.dart';
import 'unlock_way_card.dart';
import 'protection_window_editor.dart';

/// Picks what turning protection off will take, then turns it on.
class ProtectionSetupScreen extends StatelessWidget {
  const ProtectionSetupScreen({
    super.key,
    required this.passphrase,
    required this.buddy,
    required this.delayId,
    required this.delays,
    required this.summary,
    required this.shields,
    this.passphraseController,
    this.confirmController,
    this.passphraseError,
    this.passphraseWindow = false,
    this.passphraseWindowStart = 9 * 60,
    this.passphraseWindowEnd = 17 * 60,
    this.passphraseWindowDays = const {0, 1, 2, 3, 4},
    this.onPassphraseWindow,
    this.onPassphraseWindowStart,
    this.onPassphraseWindowEnd,
    this.onPassphraseWindowDay,
    this.sentence = false,
    this.sentenceController,
    this.sentenceConfirmController,
    this.sentenceError,
    this.onSentence,
    this.random = false,
    this.lengthController,
    this.lengthError,
    this.onRandom,
    this.biometric = false,
    this.onBiometric,
    this.buddyName,
    this.buddyLinked = false,
    this.ownerNote,
    this.fault,
    this.busy = false,
    this.canTurnOn = true,
    this.onBack,
    this.onPassphrase,
    this.buddyWindow = false,
    this.buddyWindowStart = 18 * 60,
    this.buddyWindowEnd = 22 * 60,
    this.buddyWindowDays = const {0, 1, 2, 3, 4},
    this.onBuddyWindow,
    this.onBuddyWindowStart,
    this.onBuddyWindowEnd,
    this.onBuddyWindowDay,
    this.onBuddy,
    this.onPair,
    this.onDelay,
    this.placement,
    this.onOwner,
    this.onTurnOn,
    this.skipLabel,
    this.onSkip,
    this.title = 'Turn On Protection',
    this.heroTitle = 'Lock-In guards itself',
    this.heroBody =
        'Its app info, its tiles, and its admin screen are '
        'blocked while this is on. Turning it off takes what '
        'you pick here.',
    this.waysHeading = 'To Turn It Off',
    this.showGuards = true,
    this.qr = false,
    this.onQr,
    this.primaryLabel = 'Turn On Protection',
    this.busyLabel = 'Turning on',
    this.later,
    this.ways,
    this.onAddWay,
  });

  final bool passphrase;
  final bool buddy;
  final String delayId;
  final List<SegmentOption> delays;
  final String summary;
  final List<EnforcedLine> shields;
  final TextEditingController? passphraseController;
  final TextEditingController? confirmController;
  final String? passphraseError;
  final bool passphraseWindow;
  final int passphraseWindowStart;
  final int passphraseWindowEnd;
  final Set<int> passphraseWindowDays;
  final ValueChanged<bool>? onPassphraseWindow;
  final ValueChanged<int>? onPassphraseWindowStart;
  final ValueChanged<int>? onPassphraseWindowEnd;
  final ValueChanged<int>? onPassphraseWindowDay;
  final bool sentence;
  final TextEditingController? sentenceController;
  final TextEditingController? sentenceConfirmController;
  final String? sentenceError;
  final ValueChanged<bool>? onSentence;
  final bool random;
  final TextEditingController? lengthController;
  final String? lengthError;
  final ValueChanged<bool>? onRandom;
  final String? buddyName;
  final bool buddyLinked;
  final String? ownerNote;
  final String? fault;
  final bool busy;
  final bool canTurnOn;
  final VoidCallback? onBack;
  final ValueChanged<bool>? onPassphrase;
  final bool buddyWindow;
  final int buddyWindowStart;
  final int buddyWindowEnd;
  final Set<int> buddyWindowDays;
  final ValueChanged<bool>? onBuddyWindow;
  final ValueChanged<int>? onBuddyWindowStart;
  final ValueChanged<int>? onBuddyWindowEnd;
  final ValueChanged<int>? onBuddyWindowDay;
  final ValueChanged<bool>? onBuddy;
  final VoidCallback? onPair;
  final ValueChanged<String>? onDelay;

  /// Shown under the delay chips. Null leaves the setup screen as it was.
  final Widget? placement;
  final VoidCallback? onOwner;
  final VoidCallback? onTurnOn;
  final String? skipLabel;
  final VoidCallback? onSkip;
  final String title;
  final String heroTitle;
  final String heroBody;
  final String waysHeading;
  final bool showGuards;
  final bool qr;
  final ValueChanged<bool>? onQr;
  final String primaryLabel;

  /// Shown on the button while [busy] is true.
  final String busyLabel;

  /// Turn On Later, placed after the wait. Null leaves the screen as it was.
  final Widget? later;

  final bool biometric;
  final ValueChanged<bool>? onBiometric;

  /// When set, these cards replace the switch list. Null keeps that list.
  final List<Widget>? ways;
  final VoidCallback? onAddWay;

  Set<UnlockWayKind> get _picked => {
    if (passphrase) UnlockWayKind.passphrase,
    if (sentence) UnlockWayKind.sentence,
    if (random) UnlockWayKind.random,
    if (buddy) UnlockWayKind.buddy,
    if (biometric) UnlockWayKind.biometric,
  };

  /// Fields for the ways that are on, under Fill In.
  List<Widget> _editors(LockinPalette palette) {
    final children = <Widget>[];
    void field(Widget child) => children.add(
      Padding(padding: const EdgeInsets.fromLTRB(16, 2, 16, 16), child: child),
    );

    if (passphrase) {
      children.add(
        const GroupRow(
          icon: Icons.key_rounded,
          tone: LockinTone.neutral,
          title: 'Passphrase',
          subtitle: 'Hashed on this phone (at least 8 characters)',
        ),
      );
      field(
        Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            LockinSecretField(
              hint: 'Enter passphrase (8+ characters)',
              controller: passphraseController,
            ),
            const SizedBox(height: 10),
            LockinSecretField(
              hint: 'Confirm passphrase',
              controller: confirmController,
              error: passphraseError,
            ),
          ],
        ),
      );
      children.add(
        GroupRow(
          icon: Icons.schedule_outlined,
          tone: LockinTone.neutral,
          title: 'Only during a window',
          subtitle: passphraseWindow
              ? 'The passphrase counts on these days'
              : 'Any day, any hour',
          trailing: LockinSwitch(
            value: passphraseWindow,
            onChanged: onPassphraseWindow,
          ),
        ),
      );
      if (passphraseWindow) {
        field(
          ProtectionWindowEditor(
            start: passphraseWindowStart,
            end: passphraseWindowEnd,
            days: passphraseWindowDays,
            onStart: onPassphraseWindowStart,
            onEnd: onPassphraseWindowEnd,
            onDay: onPassphraseWindowDay,
          ),
        );
      }
    }
    if (sentence) {
      children.add(
        const GroupRow(
          icon: Icons.notes_rounded,
          tone: LockinTone.neutral,
          title: 'Custom Text',
          subtitle: 'Saved on this phone so you can type it back (12 to 3000 characters)',
        ),
      );
      field(
        LockinTextField(
          hint: 'Enter custom text (12–3000 characters)',
          controller: sentenceController,
          minLines: 1,
          maxLength: 3000,
          buildCounter:
              (
                context, {
                required currentLength,
                required maxLength,
                required isFocused,
              }) => Text(
                '$currentLength / $maxLength',
                style: LockinType.small(palette).copyWith(color: palette.muted),
              ),
          error: sentenceError,
        ),
      );
    }
    if (random) {
      children.add(
        const GroupRow(
          icon: Icons.shuffle_rounded,
          tone: LockinTone.neutral,
          title: 'Random String Length',
          subtitle: 'A fresh mixed-case string of this length is generated when unlocking',
        ),
      );
      final currentLen =
          int.tryParse(lengthController?.text.trim() ?? '64') ?? 64;
      field(
        Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            ValuePicker<int>(
              values: const [64, 128, 256, 512, 1024, 1536, 2048, 2560, 3072],
              selected: currentLen.clamp(64, 3072),
              label: (v) => '$v chars',
              onChanged: (v) {
                if (lengthController != null) {
                  lengthController!.text = '$v';
                }
              },
            ),
            if (lengthError != null) ...[
              const SizedBox(height: 6),
              Text(
                lengthError!,
                style: LockinType.small(palette)
                    .copyWith(color: palette.danger),
              ),
            ],
          ],
        ),
      );
    }
    if (buddy && buddyLinked) {
      children.add(
        const GroupRow(
          icon: Icons.handshake_outlined,
          tone: LockinTone.neutral,
          title: 'Buddy approval',
          subtitle: 'Approves before the wait starts',
        ),
      );
      children.add(
        GroupRow(
          icon: Icons.schedule_outlined,
          tone: LockinTone.neutral,
          title: 'Buddy only during a window',
          subtitle: buddyWindow
              ? 'Approval counts on these days'
              : 'Any day, any hour',
          trailing: LockinSwitch(value: buddyWindow, onChanged: onBuddyWindow),
        ),
      );
      if (buddyWindow) {
        field(
          ProtectionWindowEditor(
            start: buddyWindowStart,
            end: buddyWindowEnd,
            days: buddyWindowDays,
            onStart: onBuddyWindowStart,
            onEnd: onBuddyWindowEnd,
            onDay: onBuddyWindowDay,
          ),
        );
      }
    }
    return children;
  }

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final name = buddyName;
    final owner = ownerNote;
    final problem = fault;
    final skip = skipLabel;
    return LockinScaffold(
      title: title,
      onBack: onBack,
      footer: Column(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          LockinButton(
            label: busy ? busyLabel : primaryLabel,
            icon: Icons.lock_outline_rounded,
            onPressed: busy || !canTurnOn ? null : onTurnOn,
          ),
          const SizedBox(height: 8),
          Text(
            problem ?? summary,
            textAlign: TextAlign.center,
            style: LockinType.small(
              palette,
            ).copyWith(color: problem == null ? palette.muted : palette.danger),
          ),
          if (skip != null) TextButton(onPressed: onSkip, child: Text(skip)),
        ],
      ),
      body: LockinList(
        children: [
          LockinCard(
            padding: const EdgeInsets.fromLTRB(18, 18, 18, 18),
            child: Row(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                const IconBadge(
                  icon: Icons.shield_outlined,
                  tone: LockinTone.accent,
                  tinted: true,
                  size: 44,
                ),
                const SizedBox(width: 14),
                Expanded(
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      Text(heroTitle, style: LockinType.title(palette)),
                      const SizedBox(height: 4),
                      Text(heroBody, style: LockinType.body(palette)),
                    ],
                  ),
                ),
              ],
            ),
          ),
          SectionLabel(text: waysHeading),
          Padding(
            padding: const EdgeInsets.symmetric(horizontal: 16, vertical: 4),
            child: Text(
              'Steps selected inside the same Way must all be completed together (AND). Add another Way if you want an alternative unlock option (OR).',
              style: LockinType.small(palette).copyWith(color: palette.muted),
            ),
          ),
          const SizedBox(height: 4),
          if (ways != null) ...[
            for (var i = 0; i < ways!.length; i++) ...[
              ways![i],
              if (i < ways!.length - 1)
                Padding(
                  padding: const EdgeInsets.symmetric(vertical: 12),
                  child: Center(
                    child: Container(
                      padding: const EdgeInsets.symmetric(
                        horizontal: 16,
                        vertical: 6,
                      ),
                      decoration: BoxDecoration(
                        color: palette.surfaceHigh,
                        borderRadius: BorderRadius.circular(16),
                        border: Border.all(color: palette.line),
                      ),
                      child: Text(
                        '— Complete Way ${i + 1} OR Way ${i + 2} —',
                        style: LockinType.small(palette).copyWith(
                          fontWeight: FontWeight.bold,
                          color: palette.text,
                        ),
                      ),
                    ),
                  ),
                ),
            ],
            const SizedBox(height: 8),
            Align(
              alignment: Alignment.centerLeft,
              child: TextButton.icon(
                onPressed: onAddWay,
                icon: const Icon(Icons.add_rounded),
                label: const Text('Add a way'),
              ),
            ),
            if (onQr != null)
              Align(
                alignment: Alignment.centerLeft,
                child: TextButton(
                  onPressed: () => onQr!(true),
                  child: const Text('Use a QR code instead'),
                ),
              ),
          ] else ...[
            GroupedCheckList<UnlockWayKind>(
              groups: [
                const CheckGroup<UnlockWayKind>(
                  title: 'Something you type',
                  items: [
                    CheckItem<UnlockWayKind>(
                      value: UnlockWayKind.passphrase,
                      title: 'Passphrase',
                      icon: Icons.key_rounded,
                      subtitle: 'Typed before the wait starts',
                    ),
                    CheckItem<UnlockWayKind>(
                      value: UnlockWayKind.sentence,
                      title: 'Custom text',
                      icon: Icons.notes_rounded,
                      subtitle: 'Type the exact text to turn it off',
                    ),
                    CheckItem<UnlockWayKind>(
                      value: UnlockWayKind.random,
                      title: 'Random string',
                      icon: Icons.shuffle_rounded,
                      subtitle: 'A new string of the length you set',
                    ),
                  ],
                ),
                CheckGroup<UnlockWayKind>(
                  title: 'Someone else',
                  items: [
                    CheckItem<UnlockWayKind>(
                      value: UnlockWayKind.buddy,
                      title: 'Buddy approval',
                      icon: Icons.handshake_outlined,
                      subtitle: buddyLinked
                          ? '${name ?? 'Your buddy'} approves first'
                          : 'No buddy linked yet',
                    ),
                  ],
                ),
              ],
              selected: _picked,
              onToggle: (kind) {
                if (kind == UnlockWayKind.buddy && !buddyLinked) {
                  onPair?.call();
                  return;
                }
                switch (kind) {
                  case UnlockWayKind.passphrase:
                    onPassphrase?.call(!passphrase);
                  case UnlockWayKind.sentence:
                    onSentence?.call(!sentence);
                  case UnlockWayKind.random:
                    onRandom?.call(!random);
                  case UnlockWayKind.buddy:
                    onBuddy?.call(!buddy);
                  case UnlockWayKind.biometric:
                    onBiometric?.call(!biometric);
                }
              },
            ),
            if (onQr != null)
              LockinGroup(
                children: [
                  GroupRow(
                    icon: Icons.qr_code_rounded,
                    tone: LockinTone.neutral,
                    title: 'QR code',
                    subtitle: 'Its own way. Not combined with another step',
                    trailing: LockinSwitch(value: qr, onChanged: onQr),
                  ),
                ],
              ),
            if (_editors(palette).isNotEmpty) ...[
              const SectionLabel(text: 'Fill In'),
              LockinGroup(children: _editors(palette)),
            ],
          ],
          if (!qr) ...[
            const SectionLabel(text: 'Then Wait'),
            ValuePicker<String>(
              values: [for (final option in delays) option.id],
              selected: delays.any((o) => o.id == delayId)
                  ? delayId
                  : (delays.isNotEmpty ? delays.first.id : '0'),
              label: (id) {
                for (final option in delays) {
                  if (option.id == id) {
                    return option.caption == null
                        ? option.label
                        : '${option.label} ${option.caption}';
                  }
                }
                return id;
              },
              onChanged: onDelay,
            ),
          ],
          if (placement != null) ...[
            const SectionLabel(text: 'Where It Sits'),
            placement!,
          ],
          ?later,
          if (showGuards) ...[
            const SectionLabel(text: 'What It Guards'),
            LockinGroup(
              children: [
                for (final shield in shields)
                  GroupRow(
                    icon: shield.icon,
                    tone: shield.mark == null
                        ? LockinTone.ok
                        : LockinTone.neutral,
                    title: shield.title,
                    subtitle: shield.mark == null
                        ? null
                        : (shield.reason ?? shield.mark),
                    trailing: shield.mark == null
                        ? Icon(Icons.check_rounded, size: 18, color: palette.ok)
                        : Text(
                            shield.mark!,
                            style: LockinType.small(palette)
                                .copyWith(color: palette.faint),
                          ),
                  ),
              ],
            ),
          ],
          if (owner != null)
            LockinCard(
              onTap: onOwner,
              padding: const EdgeInsets.fromLTRB(16, 14, 12, 14),
              child: Row(
                children: [
                  Expanded(child: Text(owner, style: LockinType.body(palette))),
                  if (onOwner != null)
                    Icon(Icons.chevron_right_rounded, color: palette.faint),
                ],
              ),
            ),
          const NoticeBanner(
            message:
                'A passphrase is hashed on this phone. Lock-In never keeps '
                'the text.',
          ),
          if (sentence)
            const NoticeBanner(
              message: 'The custom text is saved on this phone so it can be matched exactly.',
            ),
          if (random)
            const NoticeBanner(
              message:
                  'The string is chosen on this phone when you turn protection '
                  'off. It is not text you can memorize.',
            ),
          if (qr)
            const NoticeBanner(
              message:
                  'The key is shown once. This phone stores only its hash.',
            ),
        ],
      ),
    );
  }
}
