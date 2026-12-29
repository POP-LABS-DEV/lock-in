import 'dart:async';

import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

import '../data/providers.dart';
import 'decode.dart';
import 'edit_outcome.dart';
import 'present.dart';

class ProfilesPage extends ConsumerStatefulWidget {
  const ProfilesPage({super.key});

  @override
  ConsumerState<ProfilesPage> createState() => _ProfilesPageState();
}

class _ProfilesPageState extends ConsumerState<ProfilesPage> {
  List<ProfileView> _views = const [];
  Map<String, Profile> _profiles = {};
  String? _notice;
  bool _ready = false;

  @override
  void initState() {
    super.initState();
    unawaited(_load());
  }

  Future<void> _load() async {
    try {
      final bundle = decodeBundle(
        await ref.read(policyRepoProvider).readBundle(),
      );
      if (!mounted) return;
      setState(() {
        _profiles = {
          for (final profile in bundle.profiles) profile.id: profile,
        };
        _views = [
          for (final profile in bundle.profiles) profileView(profile, bundle),
        ];
        _ready = true;
      });
    } catch (error) {
      if (!mounted) return;
      setState(() {
        _ready = true;
        _notice = 'Profiles were not loaded. $error';
      });
    }
  }

  ProfileView? get _active {
    for (final view in _views) {
      if (view.enabled && view.night) return view;
    }
    for (final view in _views) {
      if (view.enabled && view.tone == LockinTone.ok) return view;
    }
    return null;
  }

  Future<void> _setProfileEnabled(Profile profile, bool enabled) async {
    var rearmMinutes = 0;
    if (!enabled) {
      final chosen = await showRearmTimerSheet(
        context,
        title:
            'Turn off ${profile.title.isNotEmpty ? profile.title : 'profile'}?',
        subtitle: 'Choose when this profile should automatically turn back on.',
      );
      if (!mounted || chosen == null) return;
      rearmMinutes = chosen;
    }
    await _apply(
      profile.deepCopy()..enabled = enabled,
      'This profile',
      enabled: enabled,
      rearmMinutes: rearmMinutes,
    );
  }

  Future<void> _apply(
    Profile profile,
    String what, {
    bool enabled = true,
    int rearmMinutes = 0,
  }) async {
    final repo = ref.read(policyRepoProvider);
    final result = await repo.applyProfile(profile.writeToBuffer());
    if (!mounted) return;
    final kind = result.kind;
    if (kind != null) {
      openGrant(context, kind);
      return;
    }
    if (result.challengeId != null) {
      final passed = await openHeldEdit(context, result);
      if (!mounted) return;
      if (passed) {
        if (enabled) {
          await repo.cancelRearm('profile:${profile.id}');
        } else if (rearmMinutes > 0) {
          await repo.scheduleRearm(
            entity: 'profile',
            entityId: profile.id,
            rearmAtUnixMs:
                DateTime.now().millisecondsSinceEpoch + rearmMinutes * 60000,
            label: profile.title,
          );
        }
      }
      if (mounted) await _load();
      return;
    }
    if (result.ok) {
      if (enabled) {
        await repo.cancelRearm('profile:${profile.id}');
      } else if (rearmMinutes > 0) {
        await repo.scheduleRearm(
          entity: 'profile',
          entityId: profile.id,
          rearmAtUnixMs:
              DateTime.now().millisecondsSinceEpoch + rearmMinutes * 60000,
          label: profile.title,
        );
      }
    }
    final line = refusalLine(result, what);
    if (line != null && mounted) setState(() => _notice = line);
    await _load();
  }

  Future<void> _open(String? id) async {
    final location = id == null
        ? '/rules/profiles/edit'
        : Uri(
            path: '/rules/profiles/edit',
            queryParameters: {'id': id},
          ).toString();
    await context.push(location);
    if (mounted) await _load();
  }

  @override
  Widget build(BuildContext context) {
    if (!_ready) {
      return LockinScaffold(
        title: 'Profiles',
        onBack: () => context.pop(),
        body: const LockinBusy(label: 'Loading profiles.'),
      );
    }
    final active = _active;
    final others = [
      for (final view in _views)
        if (view.id != active?.id) view,
    ];
    return ProfilesScreen(
      active: active,
      others: others,
      notice: _notice,
      onBack: () => context.pop(),
      onAdd: () => unawaited(_open(null)),
      onOpen: (id) {
        final profile = _profiles[id];
        if (profile != null && profile.kind == ProfileKind.PROFILE_KIND_NIGHT) {
          unawaited(context.push('/rules/night'));
          return;
        }
        unawaited(_open(id));
      },
      onEnabled: (id, enabled) {
        final profile = _profiles[id];
        if (profile == null) {
          setState(() {
            _notice = 'That profile was not changed. It is not in the bundle.';
          });
          return;
        }
        unawaited(_setProfileEnabled(profile, enabled));
      },
    );
  }
}
