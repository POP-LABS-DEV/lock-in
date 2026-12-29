import 'dart:async';

import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

import '../buddy/buddy_provider.dart';
import '../buddy/session.dart';
import '../data/providers.dart';
import '../device/facts.dart';
import '../device/protection_facts.dart';
import '../enforcer_provider.dart';
import 'classify_failure.dart';

String _phraseText(Commitment? commitment) {
  final level = commitment == null ? null : activeLevel(commitment);
  if (level == null || !level.hasUnlock()) return '';
  final paths = <UnlockPath>[
    for (final route in level.unlock.routes) ...route.steps,
    ...level.unlock.paths,
  ];
  for (final path in paths) {
    if (path.hasPhrase() && path.phrase.phrase.trim().isNotEmpty) {
      return path.phrase.phrase.trim();
    }
    if (path.hasWindow() &&
        path.window.hasPhrase() &&
        path.window.phrase.phrase.trim().isNotEmpty) {
      return path.window.phrase.phrase.trim();
    }
  }
  return '';
}

/// Barrier for one held package. You pick a category. That label does not lock it.
class ClassifyHeldPage extends ConsumerStatefulWidget {
  const ClassifyHeldPage({
    super.key,
    required this.appId,
    this.waiting = false,
  });

  final String appId;
  final bool waiting;

  @override
  ConsumerState<ClassifyHeldPage> createState() => _ClassifyHeldPageState();
}

class _ClassifyHeldPageState extends ConsumerState<ClassifyHeldPage> {
  final _passphrase = TextEditingController();
  final _sentence = TextEditingController();
  final _trusted = TextEditingController();
  final _typed = TextEditingController();
  final _route = TextEditingController();
  final _qr = TextEditingController();
  StreamSubscription<ClassifyFailure>? _failSub;
  String? _category;
  String _note = '';
  String _targetPhrase = '';
  bool _busy = false;
  bool _askNfc = false;
  bool _askQr = false;

  @override
  void initState() {
    super.initState();
    unawaited(_loadCommitment());
    if (!widget.waiting) return;
    _failSub = classifyFailureEvents.stream.listen((failure) {
      if (!mounted || failure.appId != widget.appId) return;
      setState(() => _note = failure.message);
    });
  }

  Future<void> _loadCommitment() async {
    try {
      final bytes = await ref.read(commitmentRepoProvider).read();
      if (!mounted) return;
      final phrase = _phraseText(decodeCommitment(bytes));
      if (phrase.isNotEmpty) {
        setState(() => _targetPhrase = phrase);
      }
    } catch (_) {}
  }

  @override
  void dispose() {
    unawaited(_failSub?.cancel());
    _passphrase.dispose();
    _sentence.dispose();
    _trusted.dispose();
    _typed.dispose();
    _route.dispose();
    _qr.dispose();
    super.dispose();
  }

  Future<void> _release() async {
    if (_busy) return;
    final category = _category ?? '';
    if (category.isEmpty) {
      setState(() => _note = 'Pick a category.');
      return;
    }
    setState(() {
      _busy = true;
      _note = '';
    });
    try {
      await _submit(category);
      if (!mounted) return;
      context.pop();
    } on PlatformException catch (error) {
      if (!mounted) return;
      final text = '${error.code} ${error.message ?? ''}';
      setState(() {
        _askNfc = text.contains('nfc_required');
        _askQr = text.contains('qr_required');
        _note = _refusal(text);
      });
    } catch (error) {
      if (!mounted) return;
      setState(() => _note = _refusal(error.toString()));
    } finally {
      if (mounted) setState(() => _busy = false);
    }
  }

  Future<void> _submit(String category) {
    final session = ref.read(buddySessionProvider);
    final ledger = ref.read(buddyLedgerProvider);
    return ref
        .read(enforcerProvider)
        .releaseHeldApp(
          appId: widget.appId,
          category: category,
          passphrase: _passphrase.text,
          sentence: _sentence.text,
          grant: protectionBuddyProof(ledger),
          buddyLinked: session is BuddySession,
          nowUnixMs: DateTime.now().millisecondsSinceEpoch,
          trustedSecret: _trusted.text,
          typed: _typed.text,
          utcOffsetMinutes: DateTime.now().timeZoneOffset.inMinutes,
          routeId: _route.text,
        );
  }

  Future<void> _nfc() async {
    if (_busy) return;
    setState(() => _busy = true);
    try {
      final payload = await ref.read(deviceRepoProvider).readNfcKey();
      await ref
          .read(enforcerProvider)
          .releaseHeldNfc(
            appId: widget.appId,
            category: _category ?? '',
            payload: payload,
            nowUnixMs: DateTime.now().millisecondsSinceEpoch,
          );
      if (!mounted) return;
      context.pop();
    } catch (error) {
      if (mounted) setState(() => _note = _refusal(error.toString()));
    } finally {
      if (mounted) setState(() => _busy = false);
    }
  }

  Future<void> _useCode() async {
    if (_busy) return;
    setState(() => _busy = true);
    try {
      await ref
          .read(enforcerProvider)
          .releaseHeldQr(
            appId: widget.appId,
            category: _category ?? '',
            payload: _qr.text,
            nowUnixMs: DateTime.now().millisecondsSinceEpoch,
          );
      if (!mounted) return;
      context.pop();
    } catch (error) {
      if (mounted) setState(() => _note = _refusal(error.toString()));
    } finally {
      if (mounted) setState(() => _busy = false);
    }
  }

  @override
  Widget build(BuildContext context) {
    final kind = widget.waiting
        ? HeldInstallKind.waiting
        : HeldInstallKind.classify;
    return HeldInstallScreen(
      label: widget.appId,
      kind: kind,
      category: _category,
      onCategory: (id) => setState(() => _category = id),
      note: _note,
      onBack: () => context.pop(),
      extra: kind == HeldInstallKind.waiting
          ? null
          : Column(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                LockinSecretField(hint: 'Passphrase', controller: _passphrase),
                const SizedBox(height: 12),
                if (_targetPhrase.isNotEmpty)
                  LockinSentenceField(
                    key: const Key('sentence-challenge'),
                    target: _targetPhrase,
                    controller: _sentence,
                  )
                else
                  LockinTextField(
                    hint: 'Sentence',
                    controller: _sentence,
                    minLines: 1,
                  ),
                const SizedBox(height: 12),
                LockinSecretField(
                  hint: "Trusted person's secret",
                  controller: _trusted,
                ),
                const SizedBox(height: 12),
                LockinTextField(
                  hint: 'Typed line',
                  controller: _typed,
                  minLines: 1,
                ),
                const SizedBox(height: 12),
                LockinTextField(
                  hint: 'Unlock route',
                  controller: _route,
                  minLines: 1,
                ),
                if (_askQr) ...[
                  const SizedBox(height: 12),
                  LockinTextField(
                    hint: 'QR code',
                    controller: _qr,
                    minLines: 1,
                  ),
                  const SizedBox(height: 12),
                  LockinButton(
                    label: 'Use the code',
                    onPressed: _busy ? null : () => _useCode(),
                  ),
                ],
                if (_askNfc) ...[
                  const SizedBox(height: 12),
                  LockinButton(
                    label: 'Hold the tag',
                    onPressed: _busy ? null : () => _nfc(),
                  ),
                ],
                const SizedBox(height: 16),
                LockinButton(
                  label: _busy ? 'Checking' : 'Release this app',
                  onPressed: _busy ? null : () => _release(),
                ),
              ],
            ),
    );
  }
}

String _refusal(String text) {
  if (text.contains('waiting')) {
    return 'The wait on this app is still running.';
  }
  if (text.contains('not_held')) return 'This app is not held.';
  if (text.contains('category')) return 'Pick a category.';
  return protectionRefusal(text);
}
