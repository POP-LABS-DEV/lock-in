import 'package:flutter/material.dart';

import '../../colors.dart';
import '../../icon_badge.dart';
import '../../lockin_button.dart';
import '../../lockin_card.dart';
import '../../lockin_list.dart';
import '../../lockin_pill.dart';
import '../../lockin_scaffold.dart';
import '../../lockin_switch.dart';
import '../../notice_banner.dart';
import '../../section_label.dart';
import '../../type.dart';
import 'profile_view.dart';
import 'profile_window_bar.dart';

class ProfilesScreen extends StatelessWidget {
  const ProfilesScreen({
    super.key,
    this.active,
    this.others = const [],
    this.onBack,
    this.onAdd,
    this.onOpen,
    this.onEnabled,
    this.notice,
    this.intro = 'A profile is a set of rules that turn on together.',
  });

  final ProfileView? active;
  final List<ProfileView> others;
  final VoidCallback? onBack;
  final VoidCallback? onAdd;
  final ValueChanged<String>? onOpen;
  final void Function(String id, bool enabled)? onEnabled;
  final String? notice;
  final String intro;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final running = active;
    final message = notice;
    final all = [?running, ...others];
    final totalRules = all.fold<int>(0, (acc, p) => acc + p.rules);
    final enabledCount = all.where((p) => p.enabled).length;

    return LockinScaffold(
      title: 'Profiles',
      onBack: onBack,
      footer: SizedBox(
        width: double.infinity,
        child: LockinButton(
          label: 'Add profile',
          icon: Icons.add_rounded,
          onPressed: onAdd ?? () {},
        ),
      ),
      body: LockinList(
        children: [
          if (message != null && message.isNotEmpty)
            NoticeBanner(tone: NoticeTone.warning, message: message),
          if (all.isEmpty)
            _EmptyProfilesCard(intro: intro)
          else
            _ProfilesOverviewStrip(
              totalProfiles: all.length,
              enabledCount: enabledCount,
              totalRules: totalRules,
              intro: intro,
            ),
          if (running != null) ...[
            const SectionLabel(text: 'Running Now'),
            _ActiveProfileCard(
              profile: running,
              onOpen: onOpen,
              onEnabled: onEnabled,
            ),
          ],
          if (others.isNotEmpty) ...[
            SectionLabel(
              text: running == null ? 'All Profiles' : 'Other Profiles',
              trailing: '${others.length}',
            ),
            for (final profile in others)
              _ProfileCard(
                profile: profile,
                onOpen: onOpen,
                onEnabled: onEnabled,
              ),
          ],
          if (all.isNotEmpty)
            Padding(
              padding: const EdgeInsets.only(top: 2, left: 4, right: 4),
              child: Text(
                'Tap any profile to edit its schedule, visibility, or rules.',
                style: LockinType.small(palette)
                    .copyWith(fontSize: 12, color: palette.faint),
              ),
            ),
        ],
      ),
    );
  }
}

class _EmptyProfilesCard extends StatelessWidget {
  const _EmptyProfilesCard({required this.intro});

  final String intro;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    return LockinCard(
      padding: const EdgeInsets.all(20),
      child: Row(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          const IconBadge(
            icon: Icons.layers_outlined,
            tone: LockinTone.accent,
            tinted: true,
            size: 42,
          ),
          const SizedBox(width: 14),
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(
                  'No profiles yet.',
                  style: LockinType.title(palette).copyWith(fontSize: 15),
                ),
                const SizedBox(height: 4),
                Text(intro, style: LockinType.small(palette)),
              ],
            ),
          ),
        ],
      ),
    );
  }
}

class _ProfilesOverviewStrip extends StatelessWidget {
  const _ProfilesOverviewStrip({
    required this.totalProfiles,
    required this.enabledCount,
    required this.totalRules,
    required this.intro,
  });

  final int totalProfiles;
  final int enabledCount;
  final int totalRules;
  final String intro;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    return LockinCard(
      padding: const EdgeInsets.symmetric(horizontal: 15, vertical: 13),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Text(intro, style: LockinType.small(palette)),
          const SizedBox(height: 10),
          Wrap(
            spacing: 8,
            runSpacing: 6,
            children: [
              LockinPill(
                label: '$enabledCount of $totalProfiles enabled',
                tone: enabledCount > 0 ? LockinTone.ok : LockinTone.neutral,
                dot: enabledCount > 0,
              ),
              LockinPill(
                label: '$totalRules ${totalRules == 1 ? 'rule' : 'rules'}',
                tone: LockinTone.neutral,
              ),
            ],
          ),
        ],
      ),
    );
  }
}

class _ActiveProfileCard extends StatelessWidget {
  const _ActiveProfileCard({
    required this.profile,
    this.onOpen,
    this.onEnabled,
  });

  final ProfileView profile;
  final ValueChanged<String>? onOpen;
  final void Function(String id, bool enabled)? onEnabled;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final hasWindow = profile.startMinute != null && profile.endMinute != null;
    final toggle = onEnabled;

    return LockinCard(
      onTap: () => onOpen?.call(profile.id),
      glow: palette.ok,
      borderColor: palette.ok.withValues(alpha: 0.45),
      padding: const EdgeInsets.all(16),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Row(
            crossAxisAlignment: CrossAxisAlignment.center,
            children: [
              IconBadge(
                icon: profile.icon,
                tone: LockinTone.ok,
                tinted: true,
                size: 42,
              ),
              const SizedBox(width: 12),
              Expanded(
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Row(
                      children: [
                        Flexible(
                          child: Text(
                            profile.name,
                            maxLines: 1,
                            overflow: TextOverflow.ellipsis,
                            style: LockinType.title(palette)
                                .copyWith(fontSize: 17),
                          ),
                        ),
                        const SizedBox(width: 8),
                        LockinPill(
                          label: profile.status,
                          tone: LockinTone.ok,
                          dot: true,
                        ),
                      ],
                    ),
                    const SizedBox(height: 3),
                    Text(profile.schedule, style: LockinType.small(palette)),
                  ],
                ),
              ),
              const SizedBox(width: 8),
              if (toggle != null)
                LockinSwitch(
                  value: profile.enabled,
                  onChanged: (value) => toggle(profile.id, value),
                )
              else
                Icon(Icons.chevron_right_rounded, color: palette.faint),
            ],
          ),
          if (hasWindow) ...[
            const SizedBox(height: 14),
            ProfileWindowBar(
              startMinute: profile.startMinute!,
              endMinute: profile.endMinute!,
              color: palette.ok,
            ),
          ],
          const SizedBox(height: 12),
          Divider(height: 1, color: palette.line),
          const SizedBox(height: 10),
          _ProfileFooterRow(profile: profile, activeColor: palette.ok),
        ],
      ),
    );
  }
}

class _ProfileCard extends StatelessWidget {
  const _ProfileCard({required this.profile, this.onOpen, this.onEnabled});

  final ProfileView profile;
  final ValueChanged<String>? onOpen;
  final void Function(String id, bool enabled)? onEnabled;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final live = profile.tone == LockinTone.ok;
    final scheduled = profile.tone == LockinTone.info;
    final accentColor = live
        ? palette.ok
        : (scheduled ? palette.info : palette.muted);
    final toggle = onEnabled;

    return LockinCard(
      onTap: () => onOpen?.call(profile.id),
      sideBar: profile.enabled ? accentColor : null,
      padding: const EdgeInsets.fromLTRB(18, 14, 14, 13),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Row(
            crossAxisAlignment: CrossAxisAlignment.center,
            children: [
              IconBadge(
                icon: profile.icon,
                tone: profile.tone,
                tinted: live || scheduled,
                size: 38,
              ),
              const SizedBox(width: 12),
              Expanded(
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Row(
                      children: [
                        Flexible(
                          child: Text(
                            profile.name,
                            maxLines: 1,
                            overflow: TextOverflow.ellipsis,
                            style: LockinType.title(palette)
                                .copyWith(fontSize: 15),
                          ),
                        ),
                        const SizedBox(width: 8),
                        LockinPill(
                          label: profile.status,
                          tone: profile.tone,
                          dot: live,
                        ),
                      ],
                    ),
                    const SizedBox(height: 3),
                    Text(profile.schedule, style: LockinType.small(palette)),
                  ],
                ),
              ),
              const SizedBox(width: 8),
              if (toggle != null)
                LockinSwitch(
                  value: profile.enabled,
                  onChanged: (value) => toggle(profile.id, value),
                )
              else
                Icon(Icons.chevron_right_rounded, color: palette.faint),
            ],
          ),
          const SizedBox(height: 11),
          _ProfileFooterRow(profile: profile, activeColor: accentColor),
        ],
      ),
    );
  }
}

class _ProfileFooterRow extends StatelessWidget {
  const _ProfileFooterRow({required this.profile, required this.activeColor});

  final ProfileView profile;
  final Color activeColor;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final scopeLabel = switch (profile.deviceScope) {
      'android' => 'Android',
      'linux' => 'Linux',
      _ => null,
    };
    return Row(
      children: [
        if (profile.days.isNotEmpty) ...[
          ProfileWeekdayDots(days: profile.days, activeColor: activeColor),
          const Spacer(),
        ],
        Wrap(
          spacing: 6,
          runSpacing: 6,
          crossAxisAlignment: WrapCrossAlignment.center,
          children: [
            _MetaTag(
              icon: Icons.layers_outlined,
              label:
                  '${profile.rules} ${profile.rules == 1 ? 'rule' : 'rules'}',
            ),
            if (profile.hidden)
              _MetaTag(
                icon: Icons.lock_outline_rounded,
                label: 'Hidden',
                color: palette.accent,
              ),
            if (scopeLabel != null)
              _MetaTag(
                icon: Icons.devices_outlined,
                label: scopeLabel,
                color: palette.info,
              ),
          ],
        ),
      ],
    );
  }
}

class _MetaTag extends StatelessWidget {
  const _MetaTag({required this.icon, required this.label, this.color});

  final IconData icon;
  final String label;
  final Color? color;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final ink = color ?? palette.muted;
    return Container(
      padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 4),
      decoration: BoxDecoration(
        color: color == null
            ? palette.surfaceHigh
            : color!.withValues(alpha: 0.13),
        borderRadius: BorderRadius.circular(LockinRadius.pill),
      ),
      child: Row(
        mainAxisSize: MainAxisSize.min,
        children: [
          Icon(icon, size: 12, color: ink),
          const SizedBox(width: 4),
          Text(
            label,
            style: LockinType.small(
              palette,
            ).copyWith(fontSize: 11.5, fontWeight: FontWeight.w600, color: ink),
          ),
        ],
      ),
    );
  }
}
