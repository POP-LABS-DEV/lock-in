import 'dart:async';

import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

import '../data/edit_result.dart';
import '../data/providers.dart';
import '../device/app_lock.dart';
import 'decode.dart';
import 'edit_outcome.dart';
import 'save_profile.dart';

class ProfileEditPage extends ConsumerStatefulWidget {
  const ProfileEditPage({super.key, this.profileId});

  final String? profileId;

  @override
  ConsumerState<ProfileEditPage> createState() => _ProfileEditPageState();
}

class _ProfileEditPageState extends ConsumerState<ProfileEditPage> {
  ProfileDraft? _draft;
  Profile? _base;
  String? _error;
  bool _saving = false;

  @override
  void initState() {
    super.initState();
    revealedProfiles.addListener(_onLocked);
    unawaited(_load());
  }

  @override
  void dispose() {
    revealedProfiles.removeListener(_onLocked);
    super.dispose();
  }

  void _onLocked() {
    final base = _base;
    if (!mounted || base == null || !base.hideFromAll) return;
    if (!revealedProfiles.contains(base.id)) context.pop();
  }

  Future<void> _load() async {
    try {
      final bundle = decodeBundle(
        await ref.read(policyRepoProvider).readBundle(),
      );
      final id = widget.profileId;
      if (id == null || id.isEmpty) {
        if (!mounted) return;
        final dayStarts = bundle.hasSettings()
            ? bundle.settings.dayStartsMinute
            : 0;
        setState(() => _draft = ProfileDraft(dayStartsMinute: dayStarts));
        return;
      }
      final match = bundle.profiles.where((profile) => profile.id == id);
      if (!mounted) return;
      if (match.isEmpty) {
        setState(() {
          _error = 'That profile was not opened. It is not in the bundle.';
        });
        return;
      }
      final profile = match.first;
      if (!await revealProfile(profile.id, hidden: profile.hideFromAll)) {
        if (mounted) context.pop();
        return;
      }
      if (!mounted) return;
      setState(() {
        _base = profile;
        _draft = profileDraftFrom(profile, bundle);
      });
    } catch (error) {
      if (!mounted) return;
      setState(() => _error = 'This profile was not loaded. $error');
    }
  }

  Future<void> _save(ProfileDraft draft) async {
    if (_saving) return;
    final local = profileRefusal(draft);
    if (local != null) {
      setState(() => _error = local);
      return;
    }
    _saving = true;
    try {
      final result = await ref
          .read(policyRepoProvider)
          .applyProfile(profileFromDraft(draft, base: _base).writeToBuffer());
      await _finish(result, 'This profile');
    } finally {
      _saving = false;
    }
  }

  Future<void> _remove() async {
    final base = _base;
    if (base == null) return;
    final result = await ref
        .read(policyRepoProvider)
        .applyProfile(Profile(id: base.id).writeToBuffer(), remove: true);
    await _finish(result, 'Removing this profile');
  }

  Future<void> _finish(EditResult result, String what) async {
    if (!mounted) return;
    final kind = result.kind;
    if (kind != null) {
      openGrant(context, kind);
      return;
    }
    if (result.challengeId != null) {
      final done = await openHeldEdit(context, result);
      if (!mounted) return;
      if (done) context.pop();
      return;
    }
    final line = refusalLine(result, what);
    if (line != null) {
      setState(() => _error = line);
      return;
    }
    context.pop();
  }

  @override
  Widget build(BuildContext context) {
    final draft = _draft;
    if (draft == null) {
      return LockinScaffold(
        title: 'Edit profile',
        onBack: () => context.pop(),
        body: NoticeBanner(
          message: _error ?? 'Loading this profile.',
          tone: _error == null ? NoticeTone.info : NoticeTone.warning,
        ),
      );
    }
    return ProfileEditorScreen(
      key: ValueKey(draft.id),
      draft: draft,
      error: _error,
      showDeviceScope: true,
      onBack: () => context.pop(),
      onSave: (next) => unawaited(_save(next)),
      onRemove: _base == null ? null : () => unawaited(_remove()),
    );
  }
}
