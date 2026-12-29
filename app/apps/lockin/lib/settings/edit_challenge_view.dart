part of 'edit_challenge_page.dart';

typedef _ChallengeFlags = ({
  bool pass,
  bool phrase,
  bool rand,
  bool bio,
  bool trusted,
  bool buddy,
});

String _phraseText(List<UnlockPath> paths) {
  for (final p in paths) {
    if (p.hasPhrase() && p.phrase.phrase.trim().isNotEmpty) {
      return p.phrase.phrase.trim();
    }
    if (p.hasWindow() &&
        p.window.hasPhrase() &&
        p.window.phrase.phrase.trim().isNotEmpty) {
      return p.window.phrase.phrase.trim();
    }
  }
  return '';
}

_ChallengeFlags _challengeFlags(List<UnlockPath> paths) {
  bool has(bool Function(UnlockPath p) t) => paths.any(t);
  return (
    pass: has(
      (p) => p.hasPassword() || (p.hasWindow() && p.window.hasPassword()),
    ),
    phrase: has(
      (p) => p.hasPhrase() || (p.hasWindow() && p.window.hasPhrase()),
    ),
    rand: has(
      (p) => p.hasTypedText() || (p.hasWindow() && p.window.hasTypedText()),
    ),
    bio: has(
      (p) => p.hasBiometric() || (p.hasWindow() && p.window.hasBiometric()),
    ),
    trusted: has(
      (p) =>
          p.hasTrustedPerson() ||
          (p.hasWindow() && p.window.hasTrustedPerson()),
    ),
    buddy: has((p) => p.hasBuddy() || (p.hasWindow() && p.window.hasBuddy())),
  );
}

List<Widget> _buildChallengeBarriers({
  required BuildContext context,
  required _ChallengeFlags flags,
  required int delayMinutes,
  required String targetPhrase,
  required String shownRandom,
  required bool hasMultipleRoutes,
  required bool biometricOk,
  required bool busy,
  required TextEditingController passphrase,
  required TextEditingController sentence,
  required TextEditingController trusted,
  required TextEditingController typed,
  required VoidCallback onSwitchRoute,
  required VoidCallback onSubmit,
  required VoidCallback onBiometric,
}) {
  final hasPreWait =
      flags.pass ||
      flags.phrase ||
      (flags.rand && shownRandom.isNotEmpty) ||
      flags.bio ||
      flags.trusted ||
      flags.buddy;
  return [
    if (hasMultipleRoutes)
      BarrierCard(
        icon: Icons.alt_route_rounded,
        title: 'Switch Way',
        detail: 'Choose a different way to unlock.',
        state: StageState.current,
        actionLabel: 'Change',
        onAction: onSwitchRoute,
      ),
    if (flags.pass)
      BarrierCard(
        icon: Icons.key_rounded,
        title: 'Passphrase',
        detail: 'The one you set when protection turned on.',
        state: StageState.current,
        child: LockinSecretField(
          hint: 'Passphrase',
          controller: passphrase,
          onSubmitted: (_) => onSubmit(),
        ),
      ),
    if (flags.phrase)
      BarrierCard(
        icon: Icons.notes_rounded,
        title: 'Custom Text',
        detail: targetPhrase.isNotEmpty
            ? 'Type the text below.'
            : 'Type the custom text you set when protection turned on.',
        state: StageState.current,
        child: targetPhrase.isNotEmpty
            ? LockinSentenceField(
                key: const Key('sentence-challenge'),
                target: targetPhrase,
                controller: sentence,
                onSubmitted: (_) => onSubmit(),
              )
            : LockinTextField(
                hint: 'Custom text',
                controller: sentence,
                minLines: 1,
                onSubmitted: (_) => onSubmit(),
              ),
      ),
    if (flags.rand && shownRandom.isNotEmpty)
      BarrierCard(
        icon: Icons.shuffle_rounded,
        title: 'Random String',
        detail: 'Type the string below.',
        state: StageState.current,
        child: LockinTypeLine(
          shown: shownRandom,
          hint: 'Type that string',
          controller: typed,
          onSubmitted: (_) => onSubmit(),
        ),
      ),
    if (flags.bio)
      BarrierCard(
        icon: Icons.fingerprint,
        title: 'Device Lock',
        detail: biometricOk ? 'Confirmed on this phone.' : deviceLockAsk(),
        state: biometricOk ? StageState.done : StageState.current,
        actionLabel: biometricOk ? null : 'Unlock',
        onAction: busy ? null : onBiometric,
      ),
    if (flags.trusted)
      BarrierCard(
        icon: Icons.person_outline_rounded,
        title: "Trusted Person's Secret",
        detail: 'Leave this empty when you did not set one.',
        state: StageState.current,
        child: LockinSecretField(
          hint: "Trusted Person's Secret",
          controller: trusted,
          onSubmitted: (_) => onSubmit(),
        ),
      ),
    if (flags.buddy)
      BarrierCard(
        icon: Icons.handshake_outlined,
        title: 'Buddy Approval',
        detail: 'Ask when this way needs your buddy.',
        state: StageState.current,
        actionLabel: 'Ask',
        onAction: () => openGrant(context, protectionGrantKind),
      ),
    if (delayMinutes > 0)
      BarrierCard(
        icon: Icons.hourglass_bottom_rounded,
        title: 'Wait ${delayLabel(delayMinutes)}',
        detail: 'This change stays pending until the wait ends.',
        state: hasPreWait ? StageState.waiting : StageState.current,
      ),
  ];
}

class _EditChallengeFrame extends StatelessWidget {
  const _EditChallengeFrame({
    required this.unclassified,
    required this.headline,
    required this.sentence,
    required this.onCancel,
    this.onBack,
    this.fault,
    this.note,
    this.barriers = const [],
    this.primary,
    this.onPrimary,
    this.waitLeft,
    this.cancelSecondary = false,
  });

  final bool unclassified;
  final String headline;
  final String sentence;
  final VoidCallback onCancel;
  final VoidCallback? onBack;
  final String? fault;
  final String? note;
  final List<Widget> barriers;
  final String? primary;
  final VoidCallback? onPrimary;
  final int? waitLeft;
  final bool cancelSecondary;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final tone = unclassified ? LockinTone.danger : LockinTone.accent;
    final barColor = unclassified ? palette.danger : palette.accent;
    final icon = waitLeft != null
        ? Icons.hourglass_bottom_rounded
        : (unclassified
              ? Icons.warning_amber_rounded
              : Icons.lock_outline_rounded);
    final message = fault;
    final info = note;
    final action = primary;
    return LockinScaffold(
      title: 'This Change',
      onBack: onBack ?? onCancel,
      footer: Column(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          if (action != null) ...[
            LockinButton(label: action, onPressed: onPrimary),
            const SizedBox(height: 4),
          ],
          LockinButton(
            label: 'Cancel This Change',
            kind: cancelSecondary
                ? LockinButtonKind.secondary
                : LockinButtonKind.quiet,
            onPressed: onCancel,
          ),
        ],
      ),
      body: LockinList(
        children: [
          LockinCard(
            sideBar: barColor,
            glow: barColor,
            padding: const EdgeInsets.fromLTRB(18, 16, 16, 18),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Row(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    IconBadge(icon: icon, tone: tone, tinted: true),
                    const SizedBox(width: 14),
                    Expanded(
                      child: Column(
                        crossAxisAlignment: CrossAxisAlignment.start,
                        children: [
                          LockinPill(
                            label: unclassified
                                ? 'Needs review'
                                : 'Protected change',
                            tone: tone,
                          ),
                          const SizedBox(height: 6),
                          Text(headline, style: LockinType.title(palette)),
                        ],
                      ),
                    ),
                  ],
                ),
                if (waitLeft != null) ...[
                  const SizedBox(height: 14),
                  Text(
                    '$waitLeft min left',
                    style: LockinType.numeral(palette),
                  ),
                ],
                const SizedBox(height: 12),
                Text(sentence, style: LockinType.body(palette)),
              ],
            ),
          ),
          if (message != null)
            NoticeBanner(tone: NoticeTone.warning, message: message),
          if (info != null) NoticeBanner(message: info),
          if (barriers.isNotEmpty) ...barriers,
        ],
      ),
    );
  }
}
