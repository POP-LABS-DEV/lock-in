import 'package:flutter/material.dart';

import '../colors.dart';
import '../extension_row.dart';
import '../icon_badge.dart';
import '../lockin_group.dart';
import '../lockin_scaffold.dart';
import '../lockin_switch.dart';
import '../notice_banner.dart';
import '../section_label.dart';
import '../type.dart';

/// Settings for companion extensions. The home screen links here once.
class ExtensionSettingsScreen extends StatelessWidget {
  const ExtensionSettingsScreen({
    super.key,
    required this.onBack,
    required this.showDriving,
    required this.namidaInstalled,
    required this.noVideo,
    required this.blockAllDownloads,
    required this.onDownloadProtection,
    required this.onDriving,
    required this.onNoVideo,
    required this.onBlockAllDownloads,
    this.fault,
  });

  final VoidCallback onBack;
  final bool showDriving;
  final bool namidaInstalled;
  final bool noVideo;
  final bool blockAllDownloads;
  final VoidCallback onDownloadProtection;
  final VoidCallback onDriving;
  final ValueChanged<bool> onNoVideo;
  final ValueChanged<bool> onBlockAllDownloads;
  final String? fault;

  @override
  Widget build(BuildContext context) {
    final message = fault;
    return LockinScaffold(
      title: 'Extension Settings',
      onBack: onBack,
      body: ListView(
        padding: const EdgeInsets.fromLTRB(20, 8, 20, 32),
        children: [
          const NoticeBanner(
            tone: NoticeTone.warning,
            message: wipFeatureWarning,
          ),
          const SizedBox(height: 12),
          if (message != null && message.isNotEmpty) ...[
            NoticeBanner(message: message, tone: NoticeTone.warning),
            const SizedBox(height: 16),
          ],
          const SectionLabel(text: 'Companions'),
          const SizedBox(height: 8),
          LockinGroup(
            children: [
              GroupRow(
                icon: Icons.download_for_offline_outlined,
                title: 'Download Protection',
                subtitle: 'Review queue and watcher health',
                chevron: true,
                onTap: onDownloadProtection,
              ),
              if (showDriving)
                GroupRow(
                  icon: Icons.directions_car_outlined,
                  title: 'Driving',
                  subtitle:
                      'Offline map pack, passenger override, and GPS health',
                  chevron: true,
                  onTap: onDriving,
                ),
            ],
          ),
          const SizedBox(height: 22),
          _NamidaCard(
            installed: namidaInstalled,
            noVideo: noVideo,
            blockAllDownloads: blockAllDownloads,
            onNoVideo: onNoVideo,
            onBlockAllDownloads: onBlockAllDownloads,
          ),
        ],
      ),
    );
  }
}

class _NamidaCard extends StatelessWidget {
  const _NamidaCard({
    required this.installed,
    required this.noVideo,
    required this.blockAllDownloads,
    required this.onNoVideo,
    required this.onBlockAllDownloads,
  });

  final bool installed;
  final bool noVideo;
  final bool blockAllDownloads;
  final ValueChanged<bool> onNoVideo;
  final ValueChanged<bool> onBlockAllDownloads;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    return LockinGroup(
      children: [
        Padding(
          padding: const EdgeInsets.fromLTRB(16, 14, 16, 14),
          child: Row(
            children: [
              const IconBadge(icon: Icons.library_music_outlined, size: 34),
              const SizedBox(width: 12),
              Expanded(
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Text(
                      'Namida',
                      style: LockinType.title(palette).copyWith(fontSize: 15),
                    ),
                    const SizedBox(height: 2),
                    Text(
                      installed
                          ? 'YouTube audio and downloads'
                          : 'Not installed. Turning a switch on installs it.',
                      style: LockinType.small(palette),
                    ),
                  ],
                ),
              ),
            ],
          ),
        ),
        GroupRow(
          icon: Icons.music_off_outlined,
          title: 'No Video',
          subtitle: 'Namida YouTube stays on audio. The phone pins this with Shizuku.',
          trailing: LockinSwitch(
            key: const ValueKey('namida-no-video'),
            value: noVideo,
            onChanged: onNoVideo,
          ),
        ),
        GroupRow(
          icon: Icons.block_rounded,
          tone: LockinTone.accent,
          title: 'Block All Downloads',
          subtitle: 'Deletes every Namida download. Off keeps audio and removes video.',
          trailing: LockinSwitch(
            key: const ValueKey('namida-block-all'),
            value: blockAllDownloads,
            onChanged: onBlockAllDownloads,
          ),
        ),
      ],
    );
  }
}
