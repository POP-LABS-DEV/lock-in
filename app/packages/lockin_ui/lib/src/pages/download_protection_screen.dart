import 'package:flutter/material.dart';
import 'package:flutter/services.dart';

import '../colors.dart';
import '../components/segmented_bar.dart';
import '../extension_row.dart';
import '../icon_badge.dart';
import '../lockin_busy.dart';
import '../lockin_button.dart';
import '../lockin_card.dart';
import '../lockin_group.dart';
import '../lockin_pill.dart';
import '../lockin_scaffold.dart';
import '../lockin_switch.dart';
import '../notice_banner.dart';
import '../section_label.dart';
import '../type.dart';

class DownloadProtectionView {
  const DownloadProtectionView({
    this.threatLibrary = false,
    this.useShizuku = false,
    this.detectYoutube = true,
    this.detectNsfwImages = false,
    this.detectAudioFingerprints = false,
    this.watchImages = true,
    this.watchVideo = true,
    this.watchAudio = true,
    this.watchArchives = true,
    this.graceSeconds = 30,
    this.libraryScanMaxFiles = 200,
    this.watcherOk = false,
    this.shizukuUp = false,
    this.fault = '',
    this.items = const [],
  });

  final bool threatLibrary;
  final bool useShizuku;
  final bool detectYoutube;
  final bool detectNsfwImages;
  final bool detectAudioFingerprints;
  final bool watchImages;
  final bool watchVideo;
  final bool watchAudio;
  final bool watchArchives;
  final int graceSeconds;
  final int libraryScanMaxFiles;
  final bool watcherOk;
  final bool shizukuUp;
  final String fault;
  final List<DownloadQueueViewItem> items;

  DownloadProtectionView copyWith({
    bool? threatLibrary,
    bool? useShizuku,
    bool? detectYoutube,
    bool? detectNsfwImages,
    bool? detectAudioFingerprints,
    bool? watchImages,
    bool? watchVideo,
    bool? watchAudio,
    bool? watchArchives,
    int? graceSeconds,
    int? libraryScanMaxFiles,
    bool? watcherOk,
    bool? shizukuUp,
    String? fault,
    List<DownloadQueueViewItem>? items,
  }) {
    return DownloadProtectionView(
      threatLibrary: threatLibrary ?? this.threatLibrary,
      useShizuku: useShizuku ?? this.useShizuku,
      detectYoutube: detectYoutube ?? this.detectYoutube,
      detectNsfwImages: detectNsfwImages ?? this.detectNsfwImages,
      detectAudioFingerprints:
          detectAudioFingerprints ?? this.detectAudioFingerprints,
      watchImages: watchImages ?? this.watchImages,
      watchVideo: watchVideo ?? this.watchVideo,
      watchAudio: watchAudio ?? this.watchAudio,
      watchArchives: watchArchives ?? this.watchArchives,
      graceSeconds: graceSeconds ?? this.graceSeconds,
      libraryScanMaxFiles: libraryScanMaxFiles ?? this.libraryScanMaxFiles,
      watcherOk: watcherOk ?? this.watcherOk,
      shizukuUp: shizukuUp ?? this.shizukuUp,
      fault: fault ?? this.fault,
      items: items ?? this.items,
    );
  }
}

class DownloadQueueViewItem {
  const DownloadQueueViewItem({
    required this.id,
    required this.name,
    required this.path,
    required this.mime,
    required this.sourcePackage,
    required this.tags,
    required this.risky,
    required this.observedAtUnixMs,
  });

  final String id;
  final String name;
  final String path;
  final String mime;
  final String sourcePackage;
  final List<String> tags;
  final bool risky;
  final int observedAtUnixMs;
}

/// Settings and review queue for Download Protection.
class DownloadProtectionScreen extends StatelessWidget {
  const DownloadProtectionScreen({
    super.key,
    required this.view,
    required this.onChanged,
    required this.onRefresh,
    required this.onRequestAccess,
    required this.onClear,
    required this.onQuarantine,
    required this.onBack,
    this.onSetupShizuku,
    this.protectionOn = false,
  });

  final DownloadProtectionView view;
  final ValueChanged<DownloadProtectionView> onChanged;
  final VoidCallback onRefresh;
  final VoidCallback onRequestAccess;
  final ValueChanged<String> onClear;
  final ValueChanged<String> onQuarantine;
  final VoidCallback onBack;
  final VoidCallback? onSetupShizuku;
  final bool protectionOn;

  int get _scopeCount =>
      (view.watchImages ? 1 : 0) +
      (view.watchVideo ? 1 : 0) +
      (view.watchAudio ? 1 : 0) +
      (view.watchArchives ? 1 : 0);

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final shizukuMissing = view.useShizuku && !view.shizukuUp;
    final healthy = view.watcherOk && !shizukuMissing;
    final heroTone = healthy
        ? LockinTone.ok
        : (view.watcherOk ? LockinTone.accent : LockinTone.danger);
    final heroGlow = healthy
        ? palette.ok
        : (view.watcherOk ? palette.accent : palette.danger);
    final statusPill = healthy
        ? 'Healthy'
        : (!view.watcherOk ? 'Watcher down' : 'Shizuku needed');
    final statusDetail = !view.watcherOk
        ? 'Allow storage access so Lock-In can inspect downloads. Missing signals fail closed.'
        : (shizukuMissing
              ? 'Shizuku is not running. Start it in Setup for elevated folder access.'
              : (view.useShizuku
                    ? 'Watching MediaStore, Downloads, and elevated folders via Shizuku.'
                    : 'Watching MediaStore and Downloads. Missing signals fail closed.'));

    return LockinScaffold(
      title: 'Download Protection',
      onBack: onBack,
      body: ListView(
        padding: const EdgeInsets.fromLTRB(20, 8, 20, 32),
        children: [
          const NoticeBanner(
            tone: NoticeTone.warning,
            message:
                '$wipFeatureWarning Download Protection is experimental and may miss files or trigger false positives.',
          ),
          const SizedBox(height: 12),
          LockinCard(
            glow: heroGlow,
            padding: const EdgeInsets.all(16),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                Row(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    IconBadge(
                      icon: healthy
                          ? Icons.verified_user_outlined
                          : Icons.gpp_maybe_outlined,
                      tone: heroTone,
                      size: 42,
                    ),
                    const SizedBox(width: 12),
                    Expanded(
                      child: Column(
                        crossAxisAlignment: CrossAxisAlignment.start,
                        children: [
                          Text(
                            view.watcherOk ? 'Watcher Healthy' : 'Watcher Down',
                            style: LockinType.title(palette).copyWith(
                              fontSize: 16,
                              fontWeight: FontWeight.w700,
                            ),
                          ),
                          const SizedBox(height: 3),
                          Text(statusDetail, style: LockinType.small(palette)),
                        ],
                      ),
                    ),
                    const SizedBox(width: 8),
                    LockinPill(label: statusPill, tone: heroTone, dot: true),
                  ],
                ),
                const SizedBox(height: 12),
                Wrap(
                  spacing: 6,
                  runSpacing: 6,
                  children: [
                    LockinPill(
                      label: view.threatLibrary
                          ? 'Full library'
                          : 'New downloads',
                      icon: view.threatLibrary
                          ? Icons.folder_copy_outlined
                          : Icons.download_for_offline_outlined,
                      tone: LockinTone.info,
                    ),
                    LockinPill(
                      label: '$_scopeCount of 4 scopes',
                      icon: Icons.filter_list_rounded,
                      tone: LockinTone.neutral,
                    ),
                    LockinPill(
                      label: view.items.isEmpty
                          ? 'Queue clear'
                          : '${view.items.length} to review',
                      icon: view.items.isEmpty
                          ? Icons.check_circle_outline_rounded
                          : Icons.flag_outlined,
                      tone: view.items.isEmpty
                          ? LockinTone.ok
                          : LockinTone.danger,
                    ),
                  ],
                ),
                const SizedBox(height: 14),
                Row(
                  children: [
                    Expanded(
                      child: LockinButton(
                        label: 'Scan Now',
                        icon: Icons.radar_rounded,
                        compact: true,
                        onPressed: onRefresh,
                      ),
                    ),
                    const SizedBox(width: 8),
                    Expanded(
                      child: LockinButton(
                        label: 'Allow Storage',
                        icon: Icons.folder_open_rounded,
                        kind: LockinButtonKind.secondary,
                        compact: true,
                        onPressed: onRequestAccess,
                      ),
                    ),
                  ],
                ),
              ],
            ),
          ),
          if (view.fault.isNotEmpty) ...[
            const SizedBox(height: 12),
            NoticeBanner(message: view.fault, tone: NoticeTone.warning),
          ],
          const SizedBox(height: 20),
          const SectionLabel(text: 'Threat Mode'),
          const SizedBox(height: 10),
          LockinSegmentedBar(
            selectedId: view.threatLibrary ? 'library' : 'new',
            tabs: const [
              SegmentTab(
                id: 'new',
                label: 'New Downloads',
                icon: Icons.download_rounded,
              ),
              SegmentTab(
                id: 'library',
                label: 'Full Library',
                icon: Icons.photo_library_outlined,
              ),
            ],
            onSelected: (id) =>
                onChanged(view.copyWith(threatLibrary: id == 'library')),
          ),
          const SizedBox(height: 8),
          Text(
            view.threatLibrary
                ? 'Scans incoming downloads and audits up to ${view.libraryScanMaxFiles} existing library files.'
                : 'Inspects newly downloaded files only. Existing local media is left untouched.',
            style: LockinType.small(palette),
          ),
          const SizedBox(height: 20),
          const SectionLabel(text: 'Access & Scopes'),
          const SizedBox(height: 10),
          LockinGroup(
            children: [
              GroupRow(
                icon: Icons.admin_panel_settings_outlined,
                tone: view.useShizuku
                    ? (view.shizukuUp ? LockinTone.ok : LockinTone.danger)
                    : LockinTone.neutral,
                title: 'Use Shizuku When Available',
                subtitle: view.useShizuku && !view.shizukuUp
                    ? 'Shizuku is down. Open Setup to install or start it.'
                    : 'Reaches app-private download folders. Device Owner grants access automatically.',
                trailing: LockinSwitch(
                  value: view.useShizuku,
                  onChanged: (value) =>
                      onChanged(view.copyWith(useShizuku: value)),
                ),
              ),
              if (onSetupShizuku != null)
                GroupRow(
                  icon: Icons.build_circle_outlined,
                  tone: LockinTone.info,
                  title: 'Set up Shizuku',
                  subtitle:
                      'Settings > Setup. Optional for elevated folder access.',
                  onTap: onSetupShizuku,
                  chevron: true,
                ),
              GroupRow(
                icon: Icons.image_outlined,
                tone: view.watchImages ? LockinTone.accent : LockinTone.neutral,
                title: 'Images',
                subtitle: 'JPEG, PNG, WebP, and screenshots',
                trailing: LockinSwitch(
                  value: view.watchImages,
                  onChanged: (value) =>
                      onChanged(view.copyWith(watchImages: value)),
                ),
              ),
              GroupRow(
                icon: Icons.movie_outlined,
                tone: view.watchVideo ? LockinTone.accent : LockinTone.neutral,
                title: 'Video',
                subtitle: 'MP4, MKV, WebM, and HLS streams',
                trailing: LockinSwitch(
                  value: view.watchVideo,
                  onChanged: (value) =>
                      onChanged(view.copyWith(watchVideo: value)),
                ),
              ),
              GroupRow(
                icon: Icons.graphic_eq_rounded,
                tone: view.watchAudio ? LockinTone.accent : LockinTone.neutral,
                title: 'Audio',
                subtitle: 'MP3, M4A, Opus, and voice clips',
                trailing: LockinSwitch(
                  value: view.watchAudio,
                  onChanged: (value) =>
                      onChanged(view.copyWith(watchAudio: value)),
                ),
              ),
              GroupRow(
                icon: Icons.folder_zip_outlined,
                tone: view.watchArchives
                    ? LockinTone.accent
                    : LockinTone.neutral,
                title: 'Archives',
                subtitle: 'ZIP and compressed bundles',
                trailing: LockinSwitch(
                  value: view.watchArchives,
                  onChanged: (value) =>
                      onChanged(view.copyWith(watchArchives: value)),
                ),
              ),
            ],
          ),
          const SizedBox(height: 20),
          const SectionLabel(text: 'Detectors'),
          const SizedBox(height: 10),
          LockinGroup(
            children: [
              GroupRow(
                icon: Icons.smart_display_outlined,
                tone: view.detectYoutube
                    ? LockinTone.accent
                    : LockinTone.neutral,
                title: 'YouTube / yt-dlp Style Media',
                subtitle: 'Flags video rips and stream-downloader filenames',
                trailing: LockinSwitch(
                  value: view.detectYoutube,
                  onChanged: (value) =>
                      onChanged(view.copyWith(detectYoutube: value)),
                ),
              ),
              GroupRow(
                icon: Icons.visibility_off_outlined,
                tone: view.detectNsfwImages
                    ? LockinTone.accent
                    : LockinTone.neutral,
                title: 'NSFW Images',
                subtitle: 'Off until adult weights are installed',
                trailing: LockinSwitch(
                  value: view.detectNsfwImages,
                  onChanged: (value) =>
                      onChanged(view.copyWith(detectNsfwImages: value)),
                ),
              ),
              GroupRow(
                icon: Icons.fingerprint_rounded,
                tone: view.detectAudioFingerprints
                    ? LockinTone.accent
                    : LockinTone.neutral,
                title: 'Audio Fingerprints',
                subtitle: 'Coming soon. Stays off for now.',
                trailing: LockinSwitch(
                  value: view.detectAudioFingerprints,
                  onChanged: (value) =>
                      onChanged(view.copyWith(detectAudioFingerprints: value)),
                ),
              ),
            ],
          ),
          const SizedBox(height: 20),
          SectionLabel(
            text: 'Review Queue',
            trailing: view.items.isEmpty ? 'Clear' : '${view.items.length}',
          ),
          const SizedBox(height: 10),
          if (protectionOn) ...[
            Padding(
              padding: const EdgeInsets.only(bottom: 10),
              child: Row(
                children: [
                  Icon(
                    Icons.lock_outline_rounded,
                    size: 15,
                    color: palette.muted,
                  ),
                  const SizedBox(width: 6),
                  Expanded(
                    child: Text(
                      'Clear and Quarantine ask for a typed unlock while protection is on.',
                      style: LockinType.small(palette),
                    ),
                  ),
                ],
              ),
            ),
          ],
          if (view.items.isEmpty)
            LockinCard(
              padding: const EdgeInsets.all(16),
              child: Row(
                children: [
                  const IconBadge(
                    icon: Icons.check_circle_outline_rounded,
                    tone: LockinTone.ok,
                    size: 38,
                  ),
                  const SizedBox(width: 12),
                  Expanded(
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: [
                        Text(
                          'No Unreviewed Downloads',
                          style: LockinType.title(palette),
                        ),
                        const SizedBox(height: 2),
                        Text(
                          'Flagged files appear here for clearing or quarantine.',
                          style: LockinType.small(palette),
                        ),
                      ],
                    ),
                  ),
                ],
              ),
            )
          else
            for (var i = 0; i < view.items.length; i++) ...[
              if (i > 0) const SizedBox(height: 10),
              _QueueItemCard(
                item: view.items[i],
                onClear: () => onClear(view.items[i].id),
                onQuarantine: () => onQuarantine(view.items[i].id),
              ),
            ],
        ],
      ),
    );
  }
}

class _QueueItemCard extends StatelessWidget {
  const _QueueItemCard({
    required this.item,
    required this.onClear,
    required this.onQuarantine,
  });

  final DownloadQueueViewItem item;
  final VoidCallback onClear;
  final VoidCallback onQuarantine;

  IconData _mimeIcon() {
    final lower = item.mime.toLowerCase();
    if (lower.startsWith('video') || item.tags.contains('video')) {
      return Icons.movie_outlined;
    }
    if (lower.startsWith('image') || item.tags.contains('image')) {
      return Icons.image_outlined;
    }
    if (lower.startsWith('audio') || item.tags.contains('audio')) {
      return Icons.graphic_eq_rounded;
    }
    if (lower.contains('zip') || item.tags.contains('archive')) {
      return Icons.folder_zip_outlined;
    }
    return Icons.insert_drive_file_outlined;
  }

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final tone = item.risky ? LockinTone.danger : LockinTone.info;
    return LockinCard(
      glow: item.risky ? palette.danger : null,
      padding: const EdgeInsets.all(14),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Row(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              IconBadge(icon: _mimeIcon(), tone: tone, size: 36),
              const SizedBox(width: 10),
              Expanded(
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Text(
                      item.name,
                      maxLines: 2,
                      overflow: TextOverflow.ellipsis,
                      style: LockinType.title(palette),
                    ),
                    if (item.sourcePackage.isNotEmpty) ...[
                      const SizedBox(height: 2),
                      Text(
                        item.sourcePackage,
                        maxLines: 1,
                        overflow: TextOverflow.ellipsis,
                        style: LockinType.small(palette),
                      ),
                    ],
                  ],
                ),
              ),
              if (item.risky) ...[
                const SizedBox(width: 8),
                const LockinPill(
                  label: 'Risky',
                  tone: LockinTone.danger,
                  dot: true,
                ),
              ],
            ],
          ),
          if (item.tags.isNotEmpty) ...[
            const SizedBox(height: 10),
            Wrap(
              spacing: 6,
              runSpacing: 6,
              children: [
                for (final tag in item.tags)
                  LockinPill(label: tag, tone: LockinTone.neutral),
              ],
            ),
          ],
          const SizedBox(height: 10),
          Container(
            padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 8),
            decoration: BoxDecoration(
              color: palette.surfaceHigh,
              borderRadius: BorderRadius.circular(10),
              border: Border.all(color: palette.line),
            ),
            child: Row(
              children: [
                Icon(Icons.folder_outlined, size: 14, color: palette.faint),
                const SizedBox(width: 6),
                Expanded(
                  child: Text(
                    item.path,
                    maxLines: 2,
                    overflow: TextOverflow.ellipsis,
                    style: LockinType.small(palette).copyWith(fontSize: 11.5),
                  ),
                ),
              ],
            ),
          ),
          const SizedBox(height: 12),
          Row(
            children: [
              LockinButton(
                label: 'Copy Path',
                icon: Icons.copy_rounded,
                kind: LockinButtonKind.quiet,
                compact: true,
                onPressed: () =>
                    Clipboard.setData(ClipboardData(text: item.path)),
              ),
              const Spacer(),
              LockinButton(
                label: 'Clear',
                kind: LockinButtonKind.secondary,
                compact: true,
                onPressed: onClear,
              ),
              const SizedBox(width: 8),
              LockinButton(
                label: 'Quarantine',
                kind: LockinButtonKind.danger,
                compact: true,
                onPressed: onQuarantine,
              ),
            ],
          ),
        ],
      ),
    );
  }
}

/// Loading shell used before the first snapshot lands.
class DownloadProtectionLoading extends StatelessWidget {
  const DownloadProtectionLoading({super.key, required this.onBack});

  final VoidCallback onBack;

  @override
  Widget build(BuildContext context) {
    return LockinScaffold(
      title: 'Download Protection',
      onBack: onBack,
      body: const LockinBusy(label: 'Reading download protection.'),
    );
  }
}
