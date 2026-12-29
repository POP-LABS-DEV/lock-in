import 'package:flutter/material.dart';

import '../colors.dart';
import '../components/custom_value_slider.dart';
import '../lockin_button.dart';
import '../lockin_bottom_nav.dart';
import '../lockin_scaffold.dart';
import '../type.dart';

/// One uploaded custom alarm sound shown in Settings → Alarm Sounds.
class AlarmSoundItem {
  const AlarmSoundItem({required this.id, required this.name, this.ext = ''});

  final String id;
  final String name;
  final String ext;
}

/// Settings screen for uploading, previewing, and managing custom alarm audio files.
class AlarmSoundsScreen extends StatelessWidget {
  const AlarmSoundsScreen({
    super.key,
    required this.sounds,
    required this.onBack,
    required this.onTab,
    required this.onUpload,
    this.onPreview,
    this.onStopPreview,
    this.onRemove,
    this.playingId,
    this.previewVolume = 80,
    this.onPreviewVolumeChanged,
    this.busy = false,
    this.notice,
    this.error,
  });

  final List<AlarmSoundItem> sounds;
  final VoidCallback onBack;
  final ValueChanged<LockinTab> onTab;
  final VoidCallback onUpload;
  final ValueChanged<String>? onPreview;
  final VoidCallback? onStopPreview;
  final ValueChanged<String>? onRemove;
  final String? playingId;
  final int previewVolume;
  final ValueChanged<int>? onPreviewVolumeChanged;
  final bool busy;
  final String? notice;
  final String? error;

  @override
  Widget build(BuildContext context) {
    final p = LockinPalette.of(context);
    return LockinScaffold(
      title: 'Alarm Sounds',
      onBack: onBack,
      tab: LockinTab.settings,
      onTab: onTab,
      body: ListView(
        padding: const EdgeInsets.fromLTRB(16, 12, 16, 40),
        children: [
          Container(
            padding: const EdgeInsets.all(16),
            decoration: BoxDecoration(
              color: p.surface,
              borderRadius: BorderRadius.circular(18),
              border: Border.all(color: p.line),
            ),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Row(
                  children: [
                    Container(
                      width: 40,
                      height: 40,
                      decoration: BoxDecoration(
                        color: p.accent.withValues(alpha: 0.14),
                        borderRadius: BorderRadius.circular(12),
                      ),
                      child: Icon(
                        Icons.music_note_rounded,
                        color: p.accent,
                        size: 20,
                      ),
                    ),
                    const SizedBox(width: 12),
                    Expanded(
                      child: Column(
                        crossAxisAlignment: CrossAxisAlignment.start,
                        children: [
                          Text(
                            'Custom Alarm Audio',
                            style: LockinType.title(p),
                          ),
                          const SizedBox(height: 2),
                          Text(
                            'Upload MP3, OGG, WAV, or M4A files (up to 10 MB) for Ring Alarm rules.',
                            style: LockinType.small(p),
                          ),
                        ],
                      ),
                    ),
                  ],
                ),
                const SizedBox(height: 14),
                SizedBox(
                  width: double.infinity,
                  child: LockinButton(
                    key: const Key('upload-alarm-sound-btn'),
                    label: busy ? 'Uploading audio...' : '+ Upload Audio File',
                    onPressed: busy ? null : onUpload,
                  ),
                ),
              ],
            ),
          ),
          if (error != null) ...[
            const SizedBox(height: 12),
            _Banner(text: error!, isError: true),
          ] else if (notice != null) ...[
            const SizedBox(height: 12),
            _Banner(text: notice!, isError: false),
          ],
          const SizedBox(height: 20),
          _SectionHeader('BUILT-IN'),
          const SizedBox(height: 8),
          Container(
            decoration: BoxDecoration(
              color: p.surface,
              borderRadius: BorderRadius.circular(16),
              border: Border.all(color: p.line),
            ),
            child: _SoundRow(
              name: 'Morning Bell (Default)',
              subtitle: 'Built-in alarm tone',
              playing: playingId == 'morning_bell',
              onPlayToggle: onPreview == null
                  ? null
                  : () {
                      if (playingId == 'morning_bell') {
                        onStopPreview?.call();
                      } else {
                        onPreview!('morning_bell');
                      }
                    },
            ),
          ),
          const SizedBox(height: 20),
          Row(
            children: [
              const Expanded(child: _SectionHeader('YOUR UPLOADED SOUNDS')),
              Text(
                '${sounds.length}',
                style: LockinType.small(p)
                    .copyWith(color: p.muted, fontWeight: FontWeight.w700),
              ),
            ],
          ),
          const SizedBox(height: 8),
          if (sounds.isEmpty)
            Container(
              padding: const EdgeInsets.symmetric(horizontal: 20, vertical: 26),
              decoration: BoxDecoration(
                color: p.surface,
                borderRadius: BorderRadius.circular(16),
                border: Border.all(color: p.line),
              ),
              child: Column(
                children: [
                  Icon(Icons.graphic_eq_rounded, size: 28, color: p.faint),
                  const SizedBox(height: 10),
                  Text(
                    'No uploaded sounds yet',
                    style: LockinType.body(p)
                        .copyWith(fontWeight: FontWeight.w600),
                  ),
                  const SizedBox(height: 4),
                  Text(
                    'Files are copied into Lock-In’s private store so they remain available even if you remove the original.',
                    textAlign: TextAlign.center,
                    style: LockinType.small(p),
                  ),
                ],
              ),
            )
          else
            Container(
              decoration: BoxDecoration(
                color: p.surface,
                borderRadius: BorderRadius.circular(16),
                border: Border.all(color: p.line),
              ),
              child: Column(
                children: [
                  for (var i = 0; i < sounds.length; i++) ...[
                    if (i > 0) Divider(height: 1, color: p.line),
                    _SoundRow(
                      name: sounds[i].name,
                      subtitle: sounds[i].ext.isEmpty
                          ? 'Saved in Lock-In'
                          : '${sounds[i].ext.toUpperCase()} · Saved in Lock-In',
                      playing: playingId == sounds[i].id,
                      onPlayToggle: onPreview == null
                          ? null
                          : () {
                              if (playingId == sounds[i].id) {
                                onStopPreview?.call();
                              } else {
                                onPreview!(sounds[i].id);
                              }
                            },
                      onDelete: onRemove == null
                          ? null
                          : () => onRemove!(sounds[i].id),
                    ),
                  ],
                ],
              ),
            ),
          if (onPreviewVolumeChanged != null) ...[
            const SizedBox(height: 20),
            _SectionHeader('PREVIEW LEVEL'),
            const SizedBox(height: 8),
            CustomValueSlider(
              title: 'Preview volume',
              values: const [20, 40, 50, 60, 75, 85, 100],
              selected: previewVolume,
              label: (v) => '$v%',
              unit: '%',
              minCustom: 5,
              maxCustom: 100,
              onChanged: onPreviewVolumeChanged!,
            ),
          ],
        ],
      ),
    );
  }
}

class _SectionHeader extends StatelessWidget {
  const _SectionHeader(this.text);
  final String text;

  @override
  Widget build(BuildContext context) {
    final p = LockinPalette.of(context);
    return Text(
      text,
      style: LockinType.caption(p)
          .copyWith(fontSize: 11.5, letterSpacing: 1.0, color: p.muted),
    );
  }
}

class _Banner extends StatelessWidget {
  const _Banner({required this.text, required this.isError});
  final String text;
  final bool isError;

  @override
  Widget build(BuildContext context) {
    final p = LockinPalette.of(context);
    final tone = isError ? p.danger : p.accent;
    return Container(
      padding: const EdgeInsets.symmetric(horizontal: 14, vertical: 11),
      decoration: BoxDecoration(
        color: tone.withValues(alpha: 0.12),
        borderRadius: BorderRadius.circular(12),
        border: Border.all(color: tone.withValues(alpha: 0.4)),
      ),
      child: Row(
        children: [
          Icon(
            isError
                ? Icons.error_outline_rounded
                : Icons.check_circle_outline_rounded,
            size: 18,
            color: tone,
          ),
          const SizedBox(width: 10),
          Expanded(
            child: Text(
              text,
              style: LockinType.small(p).copyWith(color: p.text),
            ),
          ),
        ],
      ),
    );
  }
}

class _SoundRow extends StatelessWidget {
  const _SoundRow({
    required this.name,
    required this.subtitle,
    required this.playing,
    this.onPlayToggle,
    this.onDelete,
  });

  final String name;
  final String subtitle;
  final bool playing;
  final VoidCallback? onPlayToggle;
  final VoidCallback? onDelete;

  @override
  Widget build(BuildContext context) {
    final p = LockinPalette.of(context);
    return Padding(
      padding: const EdgeInsets.symmetric(horizontal: 14, vertical: 12),
      child: Row(
        children: [
          Container(
            width: 36,
            height: 36,
            decoration: BoxDecoration(
              color: playing
                  ? p.accent.withValues(alpha: 0.18)
                  : p.surfaceHigh.withValues(alpha: 0.65),
              borderRadius: BorderRadius.circular(10),
            ),
            child: Icon(
              playing ? Icons.graphic_eq_rounded : Icons.audiotrack_rounded,
              size: 18,
              color: playing ? p.accent : p.muted,
            ),
          ),
          const SizedBox(width: 12),
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(
                  name,
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: LockinType.body(p)
                      .copyWith(fontWeight: FontWeight.w600),
                ),
                const SizedBox(height: 2),
                Text(
                  subtitle,
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: LockinType.small(p),
                ),
              ],
            ),
          ),
          if (onPlayToggle != null) ...[
            const SizedBox(width: 8),
            InkWell(
              borderRadius: BorderRadius.circular(LockinRadius.pill),
              onTap: onPlayToggle,
              child: Container(
                padding: const EdgeInsets.symmetric(
                  horizontal: 12,
                  vertical: 7,
                ),
                decoration: BoxDecoration(
                  color: playing
                      ? p.accent
                      : p.surfaceHigh.withValues(alpha: 0.7),
                  borderRadius: BorderRadius.circular(LockinRadius.pill),
                  border: Border.all(color: playing ? p.accent : p.line),
                ),
                child: Row(
                  mainAxisSize: MainAxisSize.min,
                  children: [
                    Icon(
                      playing ? Icons.stop_rounded : Icons.play_arrow_rounded,
                      size: 16,
                      color: playing ? p.onAccent : p.text,
                    ),
                    const SizedBox(width: 4),
                    Text(
                      playing ? 'Stop' : 'Play',
                      style: LockinType.small(p).copyWith(
                        fontWeight: FontWeight.w700,
                        color: playing ? p.onAccent : p.text,
                      ),
                    ),
                  ],
                ),
              ),
            ),
          ],
          if (onDelete != null) ...[
            const SizedBox(width: 6),
            IconButton(
              icon: Icon(
                Icons.delete_outline_rounded,
                size: 19,
                color: p.muted,
              ),
              tooltip: 'Remove sound',
              onPressed: onDelete,
            ),
          ],
        ],
      ),
    );
  }
}
