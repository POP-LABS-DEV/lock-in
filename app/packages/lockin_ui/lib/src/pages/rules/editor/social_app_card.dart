import 'package:flutter/material.dart';

import '../../../colors.dart';
import '../../../lockin_button.dart';
import '../../../lockin_chip.dart';
import '../../../lockin_text_field.dart';
import '../../../type.dart';
import '../rule_editor_screen.dart';
import '../rule_target.dart';
import '../social_app_pack.dart';
import 'editor_card.dart';
import 'option_tile.dart';
import 'rule_editor_controller.dart';

/// Granular per-surface, account, DM conversation, and push-notification controls
/// for enabled `social_app` extensions (such as Instagram).
class SocialAppCard extends StatefulWidget {
  const SocialAppCard({
    super.key,
    required this.pack,
    required this.controller,
    required this.screen,
  });

  final SocialAppPackOption pack;
  final RuleEditorController controller;
  final RuleEditorScreen screen;

  @override
  State<SocialAppCard> createState() => _SocialAppCardState();
}

class _SocialAppCardState extends State<SocialAppCard> {
  final _accountInput = TextEditingController();
  final _dmInput = TextEditingController();
  final _notifSenderInput = TextEditingController();

  /// When true, added accounts go into `exceptions` (allowlist). When false, `targets` (blocklist).
  bool _accountAllowMode = true;

  /// When true, added DM threads go into `exceptions` (allowlist). When false, `targets` (blocklist).
  bool _dmAllowMode = true;

  /// Also add `story_author` alongside `profile` when adding an account.
  bool _includeStoriesForAccount = true;

  @override
  void dispose() {
    _accountInput.dispose();
    _dmInput.dispose();
    _notifSenderInput.dispose();
    super.dispose();
  }

  SocialAppPackOption get _pack => widget.pack;
  RuleEditorController get _ctrl => widget.controller;

  int get _activeCount {
    final extId = _pack.extensionId;
    final selected = _ctrl.targets.where((t) => t.extensionId == extId).length;
    final excepted = _ctrl.socialAppExceptions
        .where((t) => t.extensionId == extId)
        .length;
    return selected + excepted;
  }

  bool _hasTarget(String kind, String key) => _ctrl.targets.any(
    (t) =>
        t.extensionId == _pack.extensionId &&
        t.kind == kind &&
        t.package.toLowerCase() == key.toLowerCase(),
  );

  bool _hasException(String kind, String key) => _ctrl.socialAppExceptions.any(
    (t) =>
        t.extensionId == _pack.extensionId &&
        t.kind == kind &&
        t.package.toLowerCase() == key.toLowerCase(),
  );

  void _toggleSurface(SocialAppSurfaceChoice choice) {
    _ctrl.toggleSocialTarget(
      extensionId: _pack.extensionId,
      appName: _pack.displayName,
      kind: 'surface',
      key: choice.key,
      label: '${_pack.displayName}: ${choice.label}',
    );
  }

  void _toggleNotifCategory(SocialAppChoice choice) {
    _ctrl.toggleSocialTarget(
      extensionId: _pack.extensionId,
      appName: _pack.displayName,
      kind: 'notif_category',
      key: choice.key,
      label: '${_pack.displayName} push: ${choice.label}',
    );
  }

  void _addAccount() {
    final raw = _accountInput.text.trim().replaceFirst(RegExp(r'^@+'), '');
    if (raw.isEmpty) return;
    _ctrl.addSocialEntity(
      extensionId: _pack.extensionId,
      kind: 'profile',
      key: raw,
      label: '@$raw',
      asException: _accountAllowMode,
    );
    if (_includeStoriesForAccount) {
      _ctrl.addSocialEntity(
        extensionId: _pack.extensionId,
        kind: 'story_author',
        key: raw,
        label: '@$raw (stories)',
        asException: _accountAllowMode,
      );
    }
    _accountInput.clear();
  }

  void _addDmThread() {
    final raw = _dmInput.text.trim();
    if (raw.isEmpty) return;
    _ctrl.addSocialEntity(
      extensionId: _pack.extensionId,
      kind: 'dm_thread',
      key: raw,
      label: raw,
      asException: _dmAllowMode,
    );
    _dmInput.clear();
  }

  void _addNotifSender() {
    final raw = _notifSenderInput.text.trim().replaceFirst(RegExp(r'^@+'), '');
    if (raw.isEmpty) return;
    _ctrl.addSocialEntity(
      extensionId: _pack.extensionId,
      kind: 'notif_sender',
      key: raw,
      label: raw,
      asException: true,
    );
    _notifSenderInput.clear();
  }

  void _applyPreset(String preset) {
    final ext = _pack.extensionId;
    final app = _pack.displayName;
    _ctrl.update(() {
      _ctrl.targets.removeWhere((t) => t.extensionId == ext);
      _ctrl.socialAppExceptions.removeWhere((t) => t.extensionId == ext);
      switch (preset) {
        case 'dm_only':
          _ctrl.targets.add(
            RuleTarget(
              name: '$app: Everything except DMs',
              package: 'non_dm',
              detail: 'DM-only mode',
              kind: 'surface',
              extensionId: ext,
              icon: Icons.layers_outlined,
            ),
          );
          if (_pack.supportsRedirect) {
            _ctrl.action = 'redirect';
            _ctrl.redirectExtensionId = ext;
            _ctrl.redirectSurfaceKey = 'direct';
            _ctrl.redirectName = 'Direct Messages';
          }
        case 'no_distractions':
          for (final entry in const [
            ('reels', 'Reels'),
            ('explore', 'Explore'),
            ('stories', 'Stories Viewer'),
            ('stories_tray', 'Stories Tray'),
            ('reels_button', 'Reels Tab Button'),
            ('explore_button', 'Explore Tab Button'),
          ]) {
            _ctrl.targets.add(
              RuleTarget(
                name: '$app: ${entry.$2}',
                package: entry.$1,
                detail: '$app in-app surface',
                kind: 'surface',
                extensionId: ext,
                icon: Icons.layers_outlined,
              ),
            );
          }
        case 'follow_requests_only':
          _ctrl.targets.addAll([
            RuleTarget(
              name: '$app: Notifications Feed',
              package: 'notifications_activity',
              detail: 'Keep Follow Requests row only',
              kind: 'surface',
              extensionId: ext,
              icon: Icons.notifications_outlined,
            ),
            RuleTarget(
              name: '$app: Suggested Accounts',
              package: 'suggested_accounts',
              detail: 'Hide suggested accounts',
              kind: 'surface',
              extensionId: ext,
              icon: Icons.visibility_off_outlined,
            ),
            RuleTarget(
              name: '$app push: Likes & Views',
              package: 'likes',
              detail: 'Push notification',
              kind: 'notif_category',
              extensionId: ext,
              icon: Icons.notifications_off_outlined,
            ),
            RuleTarget(
              name: '$app push: Suggestions & Reminders',
              package: 'reels_and_suggested',
              detail: 'Push notification',
              kind: 'notif_category',
              extensionId: ext,
              icon: Icons.notifications_off_outlined,
            ),
          ]);
          _ctrl.socialAppExceptions.add(
            RuleTarget(
              name: 'Follow Requests',
              package: 'follow_requests',
              detail: 'Keep accessible',
              kind: 'surface',
              extensionId: ext,
              icon: Icons.person_add_alt_1_outlined,
            ),
          );
          if (_pack.supportsHide) {
            _ctrl.action = 'hide';
          }
        case 'dm_allowlist':
          _ctrl.targets.addAll([
            RuleTarget(
              name: '$app: DM Conversations',
              package: 'direct_thread',
              detail: 'Block non-allowed DMs',
              kind: 'surface',
              extensionId: ext,
              icon: Icons.chat_bubble_outline_rounded,
            ),
            RuleTarget(
              name: '$app: DM Inbox List',
              package: 'direct_inbox',
              detail: 'Hide disallowed DM rows',
              kind: 'surface',
              extensionId: ext,
              icon: Icons.visibility_off_outlined,
            ),
          ]);
          _dmAllowMode = true;
      }
    });
  }

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final count = _activeCount;
    final trailing = count == 0 ? 'Not configured' : '$count active';
    final groups = <String, List<SocialAppSurfaceChoice>>{};
    for (final s in _pack.surfaces) {
      groups.putIfAbsent(s.group, () => []).add(s);
    }

    final followReqAllowed = _hasException('surface', 'follow_requests');
    final hideDmInboxRows = _hasTarget('surface', 'direct_inbox');

    final accountChips = [
      ..._ctrl.targets.where(
        (t) =>
            t.extensionId == _pack.extensionId &&
            (t.kind == 'profile' || t.kind == 'story_author'),
      ),
      ..._ctrl.socialAppExceptions.where(
        (t) =>
            t.extensionId == _pack.extensionId &&
            (t.kind == 'profile' || t.kind == 'story_author'),
      ),
    ];
    final dmChips = [
      ..._ctrl.targets.where(
        (t) => t.extensionId == _pack.extensionId && t.kind == 'dm_thread',
      ),
      ..._ctrl.socialAppExceptions.where(
        (t) => t.extensionId == _pack.extensionId && t.kind == 'dm_thread',
      ),
    ];
    final notifSenderChips = _ctrl.socialAppExceptions
        .where(
          (t) => t.extensionId == _pack.extensionId && t.kind == 'notif_sender',
        )
        .toList();

    return EditorCard(
      key: ValueKey('social-app-card-${_pack.extensionId}'),
      title: '${_pack.displayName} controls',
      trailing: trailing,
      collapsible: true,
      initiallyExpanded: count > 0,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Text(
            'Quick presets',
            style: LockinType.caption(palette).copyWith(color: palette.accent),
          ),
          const SizedBox(height: 6),
          Wrap(
            spacing: 6,
            runSpacing: 6,
            children: [
              LockinChip(
                key: const Key('preset-dm-only'),
                label: 'DM-only',
                icon: Icons.send_outlined,
                dense: true,
                onTap: () => _applyPreset('dm_only'),
              ),
              LockinChip(
                key: const Key('preset-no-distractions'),
                label: 'No Reels / Explore / Stories',
                icon: Icons.visibility_off_outlined,
                dense: true,
                onTap: () => _applyPreset('no_distractions'),
              ),
              LockinChip(
                key: const Key('preset-follow-requests'),
                label: 'Follow Requests only',
                icon: Icons.person_add_alt_1_outlined,
                dense: true,
                onTap: () => _applyPreset('follow_requests_only'),
              ),
              LockinChip(
                key: const Key('preset-dm-allowlist'),
                label: 'Only specific DMs',
                icon: Icons.mark_chat_read_outlined,
                dense: true,
                onTap: () => _applyPreset('dm_allowlist'),
              ),
            ],
          ),
          const SizedBox(height: 14),
          Divider(color: palette.line, height: 1),
          const SizedBox(height: 12),
          for (final entry in groups.entries) ...[
            Text(
              entry.key,
              style: LockinType.small(palette)
                  .copyWith(fontWeight: FontWeight.w700),
            ),
            const SizedBox(height: 6),
            Wrap(
              spacing: 6,
              runSpacing: 6,
              children: [
                for (final surface in entry.value)
                  LockinChip(
                    key: ValueKey('social-surface-${surface.key}'),
                    label: surface.label,
                    dense: true,
                    selected: _hasTarget('surface', surface.key),
                    onTap: () => _toggleSurface(surface),
                  ),
              ],
            ),
            const SizedBox(height: 12),
          ],
          OptionTile(
            name: 'Keep Follow Requests accessible',
            subtitle: 'Leave the Follow Requests banner and screen open even when Notifications are blocked or hidden',
            value: followReqAllowed,
            onChanged: (keep) => _ctrl.setSocialException(
              extensionId: _pack.extensionId,
              kind: 'surface',
              key: 'follow_requests',
              label: 'Follow Requests',
              enabled: keep,
            ),
          ),
          const SizedBox(height: 12),
          Divider(color: palette.line, height: 1),
          const SizedBox(height: 12),
          Text(
            'Specific accounts & stories',
            style: LockinType.title(palette).copyWith(fontSize: 15),
          ),
          const SizedBox(height: 4),
          Text(
            'Allow specific @handles when profiles or stories are blocked, or block specific accounts.',
            style: LockinType.small(palette),
          ),
          const SizedBox(height: 8),
          Row(
            children: [
              Expanded(
                child: LockinChip(
                  label: 'Allow only these',
                  dense: true,
                  fullWidth: true,
                  selected: _accountAllowMode,
                  onTap: () => setState(() => _accountAllowMode = true),
                ),
              ),
              const SizedBox(width: 6),
              Expanded(
                child: LockinChip(
                  label: 'Block these',
                  dense: true,
                  fullWidth: true,
                  selected: !_accountAllowMode,
                  onTap: () => setState(() => _accountAllowMode = false),
                ),
              ),
            ],
          ),
          const SizedBox(height: 6),
          OptionTile(
            name: 'Apply to their Stories too',
            subtitle:
                'Also add a Story author rule for each account added below',
            value: _includeStoriesForAccount,
            onChanged: (v) => setState(() => _includeStoriesForAccount = v),
          ),
          if (accountChips.isNotEmpty) ...[
            const SizedBox(height: 8),
            Wrap(
              spacing: 6,
              runSpacing: 6,
              children: [
                for (final item in accountChips)
                  LockinChip(
                    label: _chipLabel(
                      item,
                      _ctrl.socialAppExceptions.contains(item),
                    ),
                    icon: item.kind == 'story_author'
                        ? Icons.amp_stories_outlined
                        : Icons.alternate_email_rounded,
                    dense: true,
                    selected: _ctrl.socialAppExceptions.contains(item),
                    onRemove: () => _ctrl.removeSocialEntity(item),
                  ),
              ],
            ),
          ],
          const SizedBox(height: 8),
          Row(
            children: [
              Expanded(
                child: LockinTextField(
                  key: const Key('social-account-input'),
                  hint: '@username',
                  controller: _accountInput,
                  minLines: 1,
                ),
              ),
              const SizedBox(width: 8),
              LockinButton(
                key: const Key('social-account-add'),
                label: 'Add',
                kind: LockinButtonKind.secondary,
                compact: true,
                onPressed: _addAccount,
              ),
            ],
          ),
          const SizedBox(height: 14),
          Divider(color: palette.line, height: 1),
          const SizedBox(height: 12),
          Text(
            'Specific DM conversations',
            style: LockinType.title(palette).copyWith(fontSize: 15),
          ),
          const SizedBox(height: 4),
          Text(
            'Match a contact display name or @handle (e.g. Mom, Family Group).',
            style: LockinType.small(palette),
          ),
          const SizedBox(height: 8),
          Row(
            children: [
              Expanded(
                child: LockinChip(
                  label: 'Allow only these DMs',
                  dense: true,
                  fullWidth: true,
                  selected: _dmAllowMode,
                  onTap: () => setState(() => _dmAllowMode = true),
                ),
              ),
              const SizedBox(width: 6),
              Expanded(
                child: LockinChip(
                  label: 'Block these DMs',
                  dense: true,
                  fullWidth: true,
                  selected: !_dmAllowMode,
                  onTap: () => setState(() => _dmAllowMode = false),
                ),
              ),
            ],
          ),
          const SizedBox(height: 6),
          OptionTile(
            name: 'Hide disallowed DM rows in inbox',
            subtitle: 'Mask non-allowed conversations inside the DM inbox list when using Hide part of it',
            value: hideDmInboxRows,
            onChanged: (enabled) => _ctrl.setSocialTarget(
              extensionId: _pack.extensionId,
              kind: 'surface',
              key: 'direct_inbox',
              label: '${_pack.displayName}: DM Inbox List',
              enabled: enabled,
            ),
          ),
          if (dmChips.isNotEmpty) ...[
            const SizedBox(height: 8),
            Wrap(
              spacing: 6,
              runSpacing: 6,
              children: [
                for (final item in dmChips)
                  LockinChip(
                    label: _chipLabel(
                      item,
                      _ctrl.socialAppExceptions.contains(item),
                    ),
                    icon: Icons.chat_bubble_outline_rounded,
                    dense: true,
                    selected: _ctrl.socialAppExceptions.contains(item),
                    onRemove: () => _ctrl.removeSocialEntity(item),
                  ),
              ],
            ),
          ],
          const SizedBox(height: 8),
          Row(
            children: [
              Expanded(
                child: LockinTextField(
                  key: const Key('social-dm-input'),
                  hint: 'Mom, Church Group, or @handle',
                  controller: _dmInput,
                  minLines: 1,
                ),
              ),
              const SizedBox(width: 8),
              LockinButton(
                key: const Key('social-dm-add'),
                label: 'Add',
                kind: LockinButtonKind.secondary,
                compact: true,
                onPressed: _addDmThread,
              ),
            ],
          ),
          if (_pack.notificationCategories.isNotEmpty) ...[
            const SizedBox(height: 14),
            Divider(color: palette.line, height: 1),
            const SizedBox(height: 12),
            Text(
              'Android push notifications to silence',
              style: LockinType.title(palette).copyWith(fontSize: 15),
            ),
            const SizedBox(height: 4),
            Text(
              'Tap categories to drop from your notification shade. Leave Follow Requests unselected to keep accepting them.',
              style: LockinType.small(palette),
            ),
            const SizedBox(height: 8),
            Wrap(
              spacing: 6,
              runSpacing: 6,
              children: [
                for (final cat in _pack.notificationCategories)
                  LockinChip(
                    key: ValueKey('social-notif-${cat.key}'),
                    label: cat.label,
                    icon: Icons.notifications_off_outlined,
                    dense: true,
                    selected: _hasTarget('notif_category', cat.key),
                    onTap: () => _toggleNotifCategory(cat),
                  ),
              ],
            ),
            const SizedBox(height: 10),
            Text(
              'Always allow push notifications from',
              style: LockinType.small(palette)
                  .copyWith(fontWeight: FontWeight.w700),
            ),
            if (notifSenderChips.isNotEmpty) ...[
              const SizedBox(height: 6),
              Wrap(
                spacing: 6,
                runSpacing: 6,
                children: [
                  for (final sender in notifSenderChips)
                    LockinChip(
                      label: sender.name,
                      icon: Icons.notifications_active_outlined,
                      dense: true,
                      selected: true,
                      onRemove: () => _ctrl.removeSocialEntity(sender),
                    ),
                ],
              ),
            ],
            const SizedBox(height: 8),
            Row(
              children: [
                Expanded(
                  child: LockinTextField(
                    key: const Key('social-notif-sender-input'),
                    hint: 'Sender name or @handle',
                    controller: _notifSenderInput,
                    minLines: 1,
                  ),
                ),
                const SizedBox(width: 8),
                LockinButton(
                  key: const Key('social-notif-sender-add'),
                  label: 'Add',
                  kind: LockinButtonKind.secondary,
                  compact: true,
                  onPressed: _addNotifSender,
                ),
              ],
            ),
          ],
        ],
      ),
    );
  }

  String _chipLabel(RuleTarget item, bool isException) {
    final prefix = isException ? 'Allow: ' : 'Block: ';
    return '$prefix${item.name}';
  }
}
