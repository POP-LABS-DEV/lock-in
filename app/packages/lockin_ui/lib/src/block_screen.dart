import 'package:flutter/material.dart';

import 'colors.dart';

enum BlockChoice { goBack, continueOn, openMeant, ask }

extension BlockChoiceLabel on BlockChoice {
  String get label => switch (this) {
    BlockChoice.goBack => 'Go back',
    BlockChoice.continueOn => 'Continue',
    BlockChoice.openMeant => 'Open what you meant',
    BlockChoice.ask => 'Ask for a pass',
  };

  IconData get icon => switch (this) {
    BlockChoice.goBack => Icons.home_outlined,
    BlockChoice.continueOn => Icons.play_arrow_rounded,
    BlockChoice.openMeant => Icons.open_in_new_rounded,
    BlockChoice.ask => Icons.chat_bubble_outline_rounded,
  };
}

sealed class BlockFill {
  const BlockFill();
}

class BlockFillFallback extends BlockFill {
  const BlockFillFallback();
}

class BlockFillColor extends BlockFill {
  const BlockFillColor(this.color);

  final Color color;
}

class BlockFillGradient extends BlockFill {
  const BlockFillGradient(this.stops);

  final List<Color> stops;
}

class BlockFillImage extends BlockFill {
  const BlockFillImage(this.image);

  final ImageProvider image;
}

/// 100% opaque obsidian canvas and card tokens — zero content bleed underneath.
const blockFill = Color(0xFF111214);
const blockBody = Color(0xFFF2EEE8);
const blockMuted = Color(0xFFA29D96);
const blockFaint = Color(0xFF6F6B66);
const blockPanel = Color(0xFF1A1B1E);
const blockInset = Color(0xFF141518);
const blockSurfaceHigh = Color(0xFF25272B);
const blockLine = Color(0xFF2A2C30);
const blockLineStrong = Color(0xFF383B42);
const blockAccent = LockinColors.accent;
const blockOnAccent = LockinColors.accentInk;

const blockThemes = <(String, String, List<Color>)>[
  (
    'calm_blue',
    'Calm blue',
    [Color(0xFF1A237E), Color(0xFF283593), Color(0xFF37474F)],
  ),
  (
    'forest',
    'Forest',
    [Color(0xFF1B5E20), Color(0xFF2E7D32), Color(0xFF004D40)],
  ),
  (
    'sunset',
    'Sunset',
    [Color(0xFF6A1B9A), Color(0xFFC2185B), Color(0xFFE65100)],
  ),
  ('slate', 'Slate', [Color(0xFF263238), Color(0xFF37474F), Color(0xFF455A64)]),
  ('ocean', 'Ocean', [Color(0xFF01579B), Color(0xFF0277BD), Color(0xFF006064)]),
];

const blockSolid = Color(0xFF4A148C);

/// The phone cover, matching the unified zero-leak Lock-In block screen.
class BlockScreen extends StatelessWidget {
  const BlockScreen({
    super.key,
    required this.sentence,
    this.futureYou = '',
    this.choices = const [],
    this.fill = const BlockFillFallback(),
    this.message = '',
    this.clock = '',
    this.stats = '',
    this.source = '',
    this.onGoBack,
    this.onContinue,
    this.onOpen,
    this.onAsk,
  });

  final String sentence;
  final String futureYou;
  final List<BlockChoice> choices;
  final BlockFill fill;
  final String message;
  final String clock;
  final String stats;
  final String source;
  final VoidCallback? onGoBack;
  final VoidCallback? onContinue;
  final VoidCallback? onOpen;
  final VoidCallback? onAsk;

  @override
  Widget build(BuildContext context) {
    final lines = [
      for (final line in sentence.split('\n'))
        if (line.trim().isNotEmpty) line.trim(),
    ];
    final headline = lines.isNotEmpty ? lines.first : 'This app is blocked.';
    final detailLines = lines.length > 1 ? lines.sublist(1) : const <String>[];

    return DecoratedBox(
      decoration: _fillDecoration(fill),
      child: Stack(
        fit: StackFit.expand,
        children: [
          if (fill is BlockFillFallback)
            DecoratedBox(
              decoration: BoxDecoration(
                gradient: RadialGradient(
                  center: const Alignment(0, -1.05),
                  radius: 1.15,
                  colors: [
                    blockAccent.withValues(alpha: 0.10),
                    blockAccent.withValues(alpha: 0),
                  ],
                ),
              ),
            ),
          if (fill is BlockFillImage) ...[
            Image(
              image: (fill as BlockFillImage).image,
              fit: BoxFit.cover,
              gaplessPlayback: true,
            ),
            const ColoredBox(color: Color(0x99111214)),
          ],
          SafeArea(
            child: Column(
              children: [
                _TopBar(clock: clock),
                Expanded(
                  child: Center(
                    child: SingleChildScrollView(
                      padding: const EdgeInsets.fromLTRB(20, 8, 20, 24),
                      child: ConstrainedBox(
                        constraints: const BoxConstraints(maxWidth: 440),
                        child: Column(
                          mainAxisSize: MainAxisSize.min,
                          children: [
                            _BlockCardSurface(
                              headline: headline,
                              detailLines: detailLines,
                              message: message,
                              futureYou: futureYou,
                              stats: stats,
                              source: source,
                              choices: choices,
                              onChoice: _press,
                            ),
                            const SizedBox(height: 14),
                            Text(
                              "This app is hidden while it's blocked.",
                              textAlign: TextAlign.center,
                              style: _coverStyle(
                                blockFaint,
                                11.5,
                                FontWeight.w500,
                              ),
                            ),
                          ],
                        ),
                      ),
                    ),
                  ),
                ),
              ],
            ),
          ),
        ],
      ),
    );
  }

  VoidCallback _press(BlockChoice choice) {
    return switch (choice) {
      BlockChoice.goBack => onGoBack ?? _noop,
      BlockChoice.continueOn => onContinue ?? _noop,
      BlockChoice.openMeant => onOpen ?? _noop,
      BlockChoice.ask => onAsk ?? _noop,
    };
  }
}

void _noop() {}

class _TopBar extends StatelessWidget {
  const _TopBar({required this.clock});

  final String clock;

  @override
  Widget build(BuildContext context) {
    return Padding(
      padding: const EdgeInsets.fromLTRB(20, 12, 20, 4),
      child: Row(
        children: [
          Container(
            width: 22,
            height: 22,
            decoration: BoxDecoration(
              color: blockPanel,
              borderRadius: BorderRadius.circular(7),
              border: Border.all(color: blockLine),
            ),
            alignment: Alignment.center,
            child: const Icon(
              Icons.lock_outline_rounded,
              size: 13,
              color: blockAccent,
            ),
          ),
          const SizedBox(width: 8),
          Text(
            'LOCK-IN',
            style: _coverStyle(
              blockFaint,
              11,
              FontWeight.w700,
            ).copyWith(letterSpacing: 1.8),
          ),
          const Spacer(),
          if (clock.isNotEmpty) ...[
            Text(
              clock,
              style: _coverStyle(
                blockMuted,
                13,
                FontWeight.w600,
              ).copyWith(fontFeatures: const [FontFeature.tabularFigures()]),
            ),
            const SizedBox(width: 10),
          ],
          Container(
            padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 4),
            decoration: BoxDecoration(
              color: blockPanel,
              borderRadius: BorderRadius.circular(999),
              border: Border.all(color: blockLine),
            ),
            child: Row(
              mainAxisSize: MainAxisSize.min,
              children: [
                Container(
                  width: 6,
                  height: 6,
                  decoration: const BoxDecoration(
                    color: blockAccent,
                    shape: BoxShape.circle,
                  ),
                ),
                const SizedBox(width: 6),
                Text(
                  'Blocked',
                  style: _coverStyle(blockAccent, 11.5, FontWeight.w600),
                ),
              ],
            ),
          ),
        ],
      ),
    );
  }
}

class _BlockCardSurface extends StatelessWidget {
  const _BlockCardSurface({
    required this.headline,
    required this.detailLines,
    required this.message,
    required this.futureYou,
    required this.stats,
    required this.source,
    required this.choices,
    required this.onChoice,
  });

  final String headline;
  final List<String> detailLines;
  final String message;
  final String futureYou;
  final String stats;
  final String source;
  final List<BlockChoice> choices;
  final VoidCallback Function(BlockChoice) onChoice;

  @override
  Widget build(BuildContext context) {
    return Container(
      decoration: BoxDecoration(
        color: blockPanel,
        borderRadius: BorderRadius.circular(22),
        border: Border.all(color: blockLine),
        boxShadow: const [
          BoxShadow(
            color: Color(0x8A000000),
            blurRadius: 32,
            offset: Offset(0, 14),
          ),
        ],
      ),
      clipBehavior: Clip.antiAlias,
      child: DecoratedBox(
        decoration: BoxDecoration(
          gradient: RadialGradient(
            center: Alignment.topCenter,
            radius: 1.0,
            colors: [
              blockAccent.withValues(alpha: 0.085),
              blockAccent.withValues(alpha: 0),
            ],
          ),
        ),
        child: Padding(
          padding: const EdgeInsets.fromLTRB(22, 26, 22, 20),
          child: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              Center(
                child: Container(
                  width: 64,
                  height: 64,
                  decoration: BoxDecoration(
                    color: blockAccent.withValues(alpha: 0.07),
                    shape: BoxShape.circle,
                    border: Border.all(
                      color: blockAccent.withValues(alpha: 0.25),
                    ),
                  ),
                  alignment: Alignment.center,
                  child: Container(
                    width: 46,
                    height: 46,
                    decoration: BoxDecoration(
                      color: blockAccent.withValues(alpha: 0.15),
                      shape: BoxShape.circle,
                    ),
                    alignment: Alignment.center,
                    child: const Icon(
                      Icons.lock_outline_rounded,
                      size: 22,
                      color: blockAccent,
                    ),
                  ),
                ),
              ),
              const SizedBox(height: 14),
              Text(
                headline,
                textAlign: TextAlign.center,
                style: _coverStyle(
                  blockBody,
                  22,
                  FontWeight.w700,
                ).copyWith(letterSpacing: -0.4, height: 1.2),
              ),
              if (detailLines.isNotEmpty) ...[
                const SizedBox(height: 8),
                for (final line in detailLines)
                  Text(
                    line,
                    textAlign: TextAlign.center,
                    style: _coverStyle(blockMuted, 14.5, FontWeight.w400),
                  ),
              ],
              if (message.isNotEmpty) ...[
                const SizedBox(height: 16),
                _AccentNote(label: 'YOUR NOTE', text: message),
              ],
              if (futureYou.isNotEmpty) ...[
                const SizedBox(height: 10),
                _AccentNote(label: 'WHAT YOU MEANT TO DO', text: futureYou),
              ],
              if (stats.isNotEmpty) ...[
                const SizedBox(height: 10),
                Container(
                  padding: const EdgeInsets.symmetric(
                    horizontal: 14,
                    vertical: 10,
                  ),
                  decoration: BoxDecoration(
                    color: blockInset,
                    borderRadius: BorderRadius.circular(12),
                    border: Border.all(color: blockLine),
                  ),
                  child: Text(
                    stats,
                    textAlign: TextAlign.center,
                    style: _coverStyle(blockMuted, 13, FontWeight.w500),
                  ),
                ),
              ],
              if (choices.isNotEmpty) ...[
                const SizedBox(height: 18),
                for (var i = 0; i < choices.length; i++) ...[
                  if (i > 0) const SizedBox(height: 10),
                  _ActionButton(
                    choice: choices[i],
                    primary: choices[i] == BlockChoice.goBack,
                    onPressed: onChoice(choices[i]),
                  ),
                ],
              ],
              if (source.isNotEmpty) ...[
                const SizedBox(height: 14),
                Container(
                  padding: const EdgeInsets.symmetric(
                    horizontal: 12,
                    vertical: 10,
                  ),
                  decoration: BoxDecoration(
                    color: blockInset,
                    borderRadius: BorderRadius.circular(10),
                    border: Border.all(color: blockLine),
                  ),
                  child: Text(
                    source,
                    textAlign: TextAlign.left,
                    style: _coverStyle(
                      blockFaint,
                      11.5,
                      FontWeight.w500,
                    ).copyWith(height: 1.4),
                  ),
                ),
              ],
            ],
          ),
        ),
      ),
    );
  }
}

class _AccentNote extends StatelessWidget {
  const _AccentNote({required this.label, required this.text});

  final String label;
  final String text;

  @override
  Widget build(BuildContext context) {
    return Container(
      decoration: BoxDecoration(
        color: blockInset,
        borderRadius: BorderRadius.circular(14),
        border: Border.all(color: blockLine),
      ),
      padding: const EdgeInsets.fromLTRB(10, 11, 14, 11),
      child: IntrinsicHeight(
        child: Row(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            Container(
              width: 3,
              decoration: BoxDecoration(
                color: blockAccent.withValues(alpha: 0.85),
                borderRadius: BorderRadius.circular(999),
              ),
            ),
            const SizedBox(width: 11),
            Expanded(
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                mainAxisSize: MainAxisSize.min,
                children: [
                  Text(
                    label,
                    style: _coverStyle(
                      blockFaint,
                      10,
                      FontWeight.w700,
                    ).copyWith(letterSpacing: 1.0),
                  ),
                  const SizedBox(height: 3),
                  Text(
                    text,
                    style: _coverStyle(blockBody, 13.5, FontWeight.w400),
                  ),
                ],
              ),
            ),
          ],
        ),
      ),
    );
  }
}

class _ActionButton extends StatelessWidget {
  const _ActionButton({
    required this.choice,
    required this.primary,
    required this.onPressed,
  });

  final BlockChoice choice;
  final bool primary;
  final VoidCallback onPressed;

  @override
  Widget build(BuildContext context) {
    final fg = primary ? blockOnAccent : blockBody;
    return SizedBox(
      width: double.infinity,
      height: 48,
      child: FilledButton(
        onPressed: onPressed,
        style: FilledButton.styleFrom(
          backgroundColor: primary ? blockAccent : blockSurfaceHigh,
          foregroundColor: fg,
          elevation: 0,
          shape: RoundedRectangleBorder(
            borderRadius: BorderRadius.circular(14),
            side: primary
                ? BorderSide.none
                : const BorderSide(color: blockLineStrong),
          ),
          textStyle: const TextStyle(
            fontFamily: 'Roboto',
            fontSize: 15,
            fontWeight: FontWeight.w600,
          ),
        ),
        child: Row(
          mainAxisAlignment: MainAxisAlignment.center,
          mainAxisSize: MainAxisSize.min,
          children: [
            Icon(choice.icon, size: 18, color: fg),
            const SizedBox(width: 8),
            Flexible(
              child: Text(
                choice.label,
                maxLines: 1,
                overflow: TextOverflow.ellipsis,
              ),
            ),
          ],
        ),
      ),
    );
  }
}

TextStyle _coverStyle(Color color, double size, FontWeight weight) {
  return TextStyle(
    fontFamily: 'Roboto',
    color: color,
    fontSize: size,
    fontWeight: weight,
    height: 1.35,
  );
}

BoxDecoration _fillDecoration(BlockFill fill) {
  return switch (fill) {
    BlockFillFallback() => const BoxDecoration(color: blockFill),
    BlockFillColor(:final color) => BoxDecoration(color: color),
    BlockFillGradient(:final stops) => BoxDecoration(
      gradient: LinearGradient(
        begin: Alignment.topCenter,
        end: Alignment.bottomCenter,
        colors: stops,
      ),
    ),
    BlockFillImage() => const BoxDecoration(color: blockFill),
  };
}
