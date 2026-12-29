import 'dart:async';

import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:lockin_enforcer/lockin_enforcer.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

import '../data/edit_result.dart';
import '../data/providers.dart';
import '../device/protection_facts.dart';
import '../rules/decode.dart';
import 'settings_page.dart';

class DownloadProtectionPage extends ConsumerStatefulWidget {
  const DownloadProtectionPage({super.key});

  @override
  ConsumerState<DownloadProtectionPage> createState() =>
      _DownloadProtectionPageState();
}

class _DownloadProtectionPageState
    extends ConsumerState<DownloadProtectionPage> {
  DownloadProtectionView _view = const DownloadProtectionView();
  var _ready = false;
  var _protectionOn = false;
  String? _fault;

  @override
  void initState() {
    super.initState();
    unawaited(_load());
  }

  Future<void> _load() async {
    String? fault;
    var view = const DownloadProtectionView();
    var protected = false;
    try {
      final repo = ref.read(policyRepoProvider);
      final bundle = decodeBundle(await repo.readBundle());
      protected = bundle.hasCommitment() && protectionOn(bundle.commitment);
      view = _viewFromBundle(bundle);
      final snap = DownloadQueueSnapshot.fromBuffer(
        await Enforcer().downloadProtectionQueue(),
      );
      view = view.copyWith(
        watcherOk: snap.watcherOk,
        shizukuUp: snap.shizukuUp,
        fault: snap.fault,
        items: [
          for (final item in snap.items)
            DownloadQueueViewItem(
              id: item.id,
              name: item.displayName.isEmpty ? item.path : item.displayName,
              path: item.path,
              mime: item.mime,
              sourcePackage: item.sourcePackage,
              tags: item.tags,
              risky: item.risky,
              observedAtUnixMs: item.observedAtUnixMs.toInt(),
            ),
        ],
      );
    } catch (error) {
      fault = 'Could not read download protection. $error';
    }
    if (!mounted) return;
    setState(() {
      _view = view;
      _protectionOn = protected;
      _fault = fault;
      _ready = true;
    });
  }

  DownloadProtectionView _viewFromBundle(PolicyBundle bundle) {
    final config = bundle.hasDownloadProtection()
        ? bundle.downloadProtection
        : DownloadProtectionConfig();
    final mimes = config.mimeWatch;
    final has = mimes.isEmpty
        ? const {'image/*', 'video/*', 'audio/*', 'application/zip'}
        : mimes.toSet();
    return DownloadProtectionView(
      threatLibrary: config.threatMode == 1,
      useShizuku: config.useShizukuWhenAvailable,
      detectYoutube:
          !bundle.hasDownloadProtection() || config.detectYoutubeMedia,
      detectNsfwImages: config.detectNsfwImages,
      detectAudioFingerprints: config.detectAudioFingerprints,
      watchImages: has.any((m) => m.startsWith('image')),
      watchVideo: has.any(
        (m) => m.startsWith('video') || m.contains('mpegurl'),
      ),
      watchAudio: has.any((m) => m.startsWith('audio')),
      watchArchives: has.any((m) => m.contains('zip')),
      graceSeconds: config.graceSeconds <= 0 ? 30 : config.graceSeconds,
      libraryScanMaxFiles: config.libraryScanMaxFiles <= 0
          ? 200
          : config.libraryScanMaxFiles,
    );
  }

  Future<void> _save(DownloadProtectionView next) async {
    setState(() => _view = next);
    try {
      final repo = ref.read(policyRepoProvider);
      final bundle = decodeBundle(await repo.readBundle());
      bundle.downloadProtection = DownloadProtectionConfig(
        threatMode: next.threatLibrary ? 1 : 0,
        useShizukuWhenAvailable: next.useShizuku,
        mimeWatch: [
          if (next.watchImages) 'image/*',
          if (next.watchVideo) ...['video/*', 'application/x-mpegURL'],
          if (next.watchAudio) 'audio/*',
          if (next.watchArchives) 'application/zip',
        ],
        detectNsfwImages: next.detectNsfwImages,
        detectYoutubeMedia: next.detectYoutube,
        detectAudioFingerprints: next.detectAudioFingerprints,
        graceSeconds: next.graceSeconds,
        libraryScanMaxFiles: next.libraryScanMaxFiles,
      );
      final saved = await repo.restoreBundle(bundle.writeToBuffer());
      if (!mounted) return;
      if (!saved.ok) {
        setState(() => _fault = _saveFault(saved));
        return;
      }
      await Enforcer().refreshDownloadProtection();
      await _load();
    } catch (error) {
      if (!mounted) return;
      setState(() => _fault = 'Settings were not saved. $error');
    }
  }

  String _saveFault(EditResult saved) {
    final reason = saved.reason?.trim();
    if (reason != null && reason.isNotEmpty) return reason;
    final sentence = saved.sentence?.trim();
    if (sentence != null && sentence.isNotEmpty) return sentence;
    return 'Download protection settings need an unlock.';
  }

  Future<bool> _challengeIfNeeded() async {
    if (!_protectionOn) return true;
    final enforcer = Enforcer();
    final prompt = await enforcer.typedChallenge();
    if (!mounted) return false;
    final controller = TextEditingController();
    final ok = await showDialog<bool>(
      context: context,
      builder: (context) {
        return AlertDialog(
          title: const Text('Unlock to Continue'),
          content: Column(
            mainAxisSize: MainAxisSize.min,
            children: [
              Text(prompt),
              TextField(controller: controller, autofocus: true),
            ],
          ),
          actions: [
            TextButton(
              onPressed: () => Navigator.pop(context, false),
              child: const Text('Cancel'),
            ),
            TextButton(
              onPressed: () => Navigator.pop(context, true),
              child: const Text('Continue'),
            ),
          ],
        );
      },
    );
    if (ok != true) return false;
    return enforcer.checkTyped(
      controller.text,
      DateTime.now().millisecondsSinceEpoch,
    );
  }

  Future<void> _clear(String id) async {
    if (!await _challengeIfNeeded()) {
      if (!mounted) return;
      setState(() => _fault = 'Typed unlock failed.');
      return;
    }
    await Enforcer().clearDownloadProtectionItem(id);
    await _load();
  }

  Future<void> _quarantine(String id) async {
    if (!await _challengeIfNeeded()) {
      if (!mounted) return;
      setState(() => _fault = 'Typed unlock failed.');
      return;
    }
    await Enforcer().quarantineDownloadProtectionItem(id);
    await _load();
  }

  @override
  Widget build(BuildContext context) {
    if (!_ready) {
      return DownloadProtectionLoading(onBack: () => settingsBack(context));
    }
    final shown = _fault == null || _fault!.isEmpty
        ? _view
        : _view.copyWith(fault: _fault!);
    return DownloadProtectionScreen(
      view: shown,
      protectionOn: _protectionOn,
      onChanged: (next) => unawaited(_save(next)),
      onRefresh: () => unawaited(() async {
        await Enforcer().refreshDownloadProtection();
        await _load();
      }()),
      onRequestAccess: () => unawaited(() async {
        await Enforcer().requestDownloadProtectionAccess();
        await _load();
      }()),
      onClear: (id) => unawaited(_clear(id)),
      onQuarantine: (id) => unawaited(_quarantine(id)),
      onSetupShizuku: () => unawaited(context.push('/settings/setup')),
      onBack: () => settingsBack(context),
    );
  }
}
