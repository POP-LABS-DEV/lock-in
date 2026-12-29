import 'package:flutter/material.dart';

import 'block_screen.dart';
import 'colors.dart';
import 'lockin_button.dart';
import 'lockin_group.dart';
import 'lockin_list.dart';
import 'lockin_scaffold.dart';
import 'lockin_switch.dart';
import 'lockin_text_field.dart';
import 'section_label.dart';
import 'type.dart';

enum BlockLookKind { fallback, solid, theme, image }

const blockPhotoCap = 12;
const blockMessageCap = 160;
const blockCycleSteps = <int>[0, 5, 15, 30, 60];

class BlockLookValue {
  const BlockLookValue({
    this.kind = BlockLookKind.fallback,
    this.themeId = '',
    this.imageIds = const [],
    this.cycleSeconds = 0,
    this.message = '',
    this.showClock = false,
    this.showStats = false,
    this.showSource = false,
  });

  final BlockLookKind kind;
  final String themeId;
  final List<String> imageIds;
  final int cycleSeconds;
  final String message;
  final bool showClock;
  final bool showStats;
  final bool showSource;
}

String blockCycleLabel(int seconds) {
  if (seconds <= 0) return 'Keep one photo';
  return 'Every $seconds s';
}

/// Snaps an unknown saved value onto the nearest step.
int snapBlockCycle(int seconds) {
  if (seconds <= 0) return 0;
  var best = blockCycleSteps.first;
  var distance = (seconds - best).abs();
  for (final step in blockCycleSteps) {
    final gap = (seconds - step).abs();
    if (gap < distance) {
      best = step;
      distance = gap;
    }
  }
  return best;
}

int nextBlockCycle(int seconds) {
  final snapped = snapBlockCycle(seconds);
  final index = blockCycleSteps.indexOf(snapped);
  if (index < 0) return 0;
  return blockCycleSteps[(index + 1) % blockCycleSteps.length];
}

String blockMessage(String raw) {
  final trimmed = raw.trim();
  if (trimmed.length <= blockMessageCap) return trimmed;
  return trimmed.substring(0, blockMessageCap);
}

/// Settings for the cover: a line, what else to show, look, and photo set.
class BlockLookScreen extends StatefulWidget {
  const BlockLookScreen({
    super.key,
    this.value = const BlockLookValue(),
    this.messageController,
    this.onBack,
    this.onDefault,
    this.onSolid,
    this.onTheme,
    this.onChooseImage,
    this.onAddPhotos,
    this.onRemoveImage,
    this.onCycleSeconds,
    this.onMessageDone,
    this.onClock,
    this.onStats,
    this.onSource,
    this.previewPhoto,
    this.solidColor = const Color(0xFF4A148C),
  });

  final BlockLookValue value;
  final TextEditingController? messageController;
  final VoidCallback? onBack;
  final VoidCallback? onDefault;
  final VoidCallback? onSolid;
  final ValueChanged<String>? onTheme;
  final VoidCallback? onChooseImage;
  final VoidCallback? onAddPhotos;
  final ValueChanged<String>? onRemoveImage;
  final ValueChanged<int>? onCycleSeconds;
  final VoidCallback? onMessageDone;
  final ValueChanged<bool>? onClock;
  final ValueChanged<bool>? onStats;
  final ValueChanged<bool>? onSource;
  final ImageProvider? previewPhoto;
  final Color solidColor;

  @override
  State<BlockLookScreen> createState() => _BlockLookScreenState();
}

class _BlockLookScreenState extends State<BlockLookScreen> {
  final _messageKey = GlobalKey();

  bool _selected(BlockLookKind kind, [String themeId = '']) {
    if (widget.value.kind != kind) return false;
    if (kind == BlockLookKind.theme) return widget.value.themeId == themeId;
    return true;
  }

  void _focusMessage(bool focused) {
    if (focused) {
      WidgetsBinding.instance.addPostFrameCallback((_) {
        final target = _messageKey.currentContext;
        if (target == null || !target.mounted) return;
        Scrollable.ensureVisible(
          target,
          duration: const Duration(milliseconds: 180),
          curve: Curves.easeOut,
          alignment: 0.2,
        );
      });
      return;
    }
    widget.onMessageDone?.call();
  }

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final value = widget.value;
    Widget mark(bool on) {
      if (!on) return const SizedBox(width: 22);
      return Icon(Icons.check_rounded, color: palette.text);
    }

    final photos = value.imageIds;
    final cycle = snapBlockCycle(value.cycleSeconds);
    // MainActivity handles keyboard|screenSize itself, so the window never
    // resizes. Padding by the keyboard lets the cover line scroll clear.
    return LockinScaffold(
      title: 'Block screen',
      onBack: widget.onBack,
      body: Padding(
        padding: EdgeInsets.only(
          bottom: MediaQuery.viewInsetsOf(context).bottom,
        ),
        child: LockinList(
          children: [
            _BlockPreview(
              value: value,
              messageListenable: widget.messageController,
              solidColor: widget.solidColor,
              previewPhoto: widget.previewPhoto,
            ),
            const SectionLabel(text: 'Your note'),
            Focus(
              onFocusChange: _focusMessage,
              child: KeyedSubtree(
                key: _messageKey,
                child: LockinTextField(
                  controller: widget.messageController,
                  hint: 'Write a short reminder for yourself',
                  minLines: 1,
                ),
              ),
            ),
            LockinGroup(
              children: [
                GroupRow(
                  title: 'Clock',
                  subtitle: 'Show the current time',
                  icon: Icons.schedule_outlined,
                  trailing: LockinSwitch(
                    value: value.showClock,
                    onChanged: widget.onClock,
                  ),
                ),
                GroupRow(
                  title: 'Statistics',
                  subtitle: 'Blocks today and time spent in this app',
                  icon: Icons.bar_chart_outlined,
                  trailing: LockinSwitch(
                    value: value.showStats,
                    onChanged: widget.onStats,
                  ),
                ),
                GroupRow(
                  title: 'Rule details',
                  subtitle: 'Show which rule blocked this app',
                  icon: Icons.bug_report_outlined,
                  trailing: LockinSwitch(
                    value: value.showSource,
                    onChanged: widget.onSource,
                  ),
                ),
              ],
            ),
            const SectionLabel(text: 'Background'),
            LockinGroup(
              children: [
                GroupRow(
                  title: 'Default',
                  icon: Icons.layers_outlined,
                  trailing: mark(_selected(BlockLookKind.fallback)),
                  onTap: widget.onDefault,
                ),
                GroupRow(
                  title: 'Solid',
                  icon: Icons.square_outlined,
                  trailing: mark(_selected(BlockLookKind.solid)),
                  onTap: widget.onSolid,
                ),
                for (final theme in blockThemes)
                  GroupRow(
                    title: theme.$2,
                    icon: Icons.palette_outlined,
                    trailing: mark(_selected(BlockLookKind.theme, theme.$1)),
                    onTap: () => widget.onTheme?.call(theme.$1),
                  ),
                GroupRow(
                  title: 'Photos',
                  subtitle: photos.isEmpty
                      ? 'Use pictures from Files'
                      : '${photos.length} ready',
                  icon: Icons.image_outlined,
                  trailing: mark(_selected(BlockLookKind.image)),
                  onTap: widget.onChooseImage,
                ),
              ],
            ),
            const SectionLabel(text: 'Photos'),
            LockinGroup(
              children: [
                GroupRow(
                  title: 'Add from Files',
                  subtitle: photos.length >= blockPhotoCap
                      ? '$blockPhotoCap photos is the limit'
                      : 'Pick one or several',
                  icon: Icons.folder_outlined,
                  onTap: photos.length >= blockPhotoCap
                      ? null
                      : widget.onAddPhotos,
                ),
                for (var i = 0; i < photos.length; i++)
                  GroupRow(
                    title: 'Photo ${i + 1}',
                    icon: Icons.image_outlined,
                    trailing: IconButton(
                      onPressed: () => widget.onRemoveImage?.call(photos[i]),
                      visualDensity: VisualDensity.compact,
                      padding: EdgeInsets.zero,
                      constraints: const BoxConstraints(
                        minWidth: 32,
                        minHeight: 32,
                      ),
                      icon: Icon(Icons.close_rounded, color: palette.faint),
                      tooltip: 'Remove photo ${i + 1}',
                    ),
                  ),
              ],
            ),
            if (photos.length >= 2) ...[
              const SectionLabel(text: 'While blocked'),
              Text(
                'Picks a random photo, skipping the last three shown.',
                style: LockinType.small(palette),
              ),
              LockinGroup(
                children: [
                  Padding(
                    padding: const EdgeInsets.fromLTRB(16, 12, 16, 4),
                    child: Row(
                      children: [
                        Expanded(
                          child: Text(
                            'Change photo',
                            style: LockinType.body(palette),
                          ),
                        ),
                        Text(
                          blockCycleLabel(cycle),
                          style: LockinType.small(palette),
                        ),
                      ],
                    ),
                  ),
                  SliderTheme(
                    data: SliderTheme.of(context).copyWith(
                      activeTrackColor: palette.accent,
                      inactiveTrackColor: palette.line,
                      thumbColor: palette.accent,
                      overlayColor: palette.accent.withValues(alpha: 0.16),
                      valueIndicatorColor: palette.surfaceHigh,
                      valueIndicatorTextStyle: LockinType.small(palette),
                    ),
                    child: Slider(
                      value: blockCycleSteps.indexOf(cycle).toDouble(),
                      min: 0,
                      max: (blockCycleSteps.length - 1).toDouble(),
                      divisions: blockCycleSteps.length - 1,
                      label: blockCycleLabel(cycle),
                      onChanged: (raw) {
                        widget.onCycleSeconds?.call(
                          blockCycleSteps[raw.round()],
                        );
                      },
                    ),
                  ),
                ],
              ),
            ],
          ],
        ),
      ),
    );
  }
}

const _previewApp = 'Instagram';
const _previewReason = 'Daily limit reached';
const _previewStats = '3 blocks today · 42m';
const _previewSource = 'Daily limit · Instagram';
const _previewClock = '9:41';

class _BlockPreview extends StatelessWidget {
  const _BlockPreview({
    required this.value,
    required this.messageListenable,
    required this.solidColor,
    required this.previewPhoto,
  });

  final BlockLookValue value;
  final Listenable? messageListenable;
  final Color solidColor;
  final ImageProvider? previewPhoto;

  @override
  Widget build(BuildContext context) {
    final listenable = messageListenable;
    if (listenable == null) {
      return _frame(context, value.message);
    }
    return ListenableBuilder(
      listenable: listenable,
      builder: (context, _) {
        final live = messageListenable is TextEditingController
            ? (messageListenable as TextEditingController).text
            : value.message;
        return _frame(context, live);
      },
    );
  }

  Widget _frame(BuildContext context, String message) {
    final palette = LockinPalette.of(context);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        const SectionLabel(text: 'Preview'),
        const SizedBox(height: 8),
        DecoratedBox(
          decoration: BoxDecoration(
            borderRadius: BorderRadius.circular(18),
            border: Border.all(color: palette.line),
          ),
          child: ClipRRect(
            borderRadius: BorderRadius.circular(18),
            child: GestureDetector(
              key: const ValueKey('block-preview'),
              onTap: () => _openFull(context, message),
              child: SizedBox(
                height: 280,
                width: double.infinity,
                child: ColoredBox(
                  color: palette.surfaceHigh.withValues(alpha: 0.45),
                  child: Padding(
                    padding: const EdgeInsets.symmetric(vertical: 10),
                    child: FittedBox(
                      fit: BoxFit.contain,
                      alignment: Alignment.topCenter,
                      child: DecoratedBox(
                        decoration: BoxDecoration(
                          borderRadius: BorderRadius.circular(24),
                          border: Border.all(color: palette.line),
                        ),
                        child: ClipRRect(
                          borderRadius: BorderRadius.circular(24),
                          child: SizedBox(
                            width: 390,
                            height: 680,
                            child: IgnorePointer(
                              child: _screen(message, interactive: false),
                            ),
                          ),
                        ),
                      ),
                    ),
                  ),
                ),
              ),
            ),
          ),
        ),
        const SizedBox(height: 10),
        LockinButton(
          key: const ValueKey('block-preview-full'),
          label: 'Full Preview',
          kind: LockinButtonKind.secondary,
          icon: Icons.open_in_full_rounded,
          onPressed: () => _openFull(context, message),
        ),
      ],
    );
  }

  void _openFull(BuildContext context, String message) {
    final listenable = messageListenable;
    showDialog<void>(
      context: context,
      barrierColor: const Color(0xFF000000),
      builder: (dialogContext) {
        Widget page(String live) {
          return Stack(
            fit: StackFit.expand,
            children: [
              _screen(
                live,
                interactive: true,
                onGoBack: () => Navigator.of(dialogContext).pop(),
              ),
              Positioned(
                top: 8,
                right: 8,
                child: IconButton(
                  tooltip: 'Close',
                  color: const Color(0xFFF2EEE8),
                  onPressed: () => Navigator.of(dialogContext).pop(),
                  icon: const Icon(Icons.close_rounded),
                ),
              ),
            ],
          );
        }

        final body = listenable == null
            ? page(message)
            : ListenableBuilder(
                listenable: listenable,
                builder: (context, _) {
                  final live = listenable is TextEditingController
                      ? listenable.text
                      : message;
                  return page(live);
                },
              );
        return Dialog.fullscreen(child: body);
      },
    );
  }

  Widget _screen(
    String message, {
    required bool interactive,
    VoidCallback? onGoBack,
  }) {
    return BlockScreen(
      sentence: '$_previewApp\n$_previewReason',
      message: message,
      clock: value.showClock ? _previewClock : '',
      stats: value.showStats ? _previewStats : '',
      source: value.showSource ? _previewSource : '',
      fill: _fill(),
      choices: const [BlockChoice.goBack],
      onGoBack: interactive ? onGoBack : null,
    );
  }

  BlockFill _fill() {
    switch (value.kind) {
      case BlockLookKind.fallback:
        return const BlockFillFallback();
      case BlockLookKind.solid:
        return BlockFillColor(solidColor);
      case BlockLookKind.theme:
        for (final theme in blockThemes) {
          if (theme.$1 == value.themeId) return BlockFillGradient(theme.$3);
        }
        return const BlockFillFallback();
      case BlockLookKind.image:
        final photo = previewPhoto;
        if (photo != null) return BlockFillImage(photo);
        return const BlockFillFallback();
    }
  }
}
