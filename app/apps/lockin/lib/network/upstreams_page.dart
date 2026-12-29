import 'dart:async';

import 'package:file_picker/file_picker.dart';
import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:lockin_ui/lockin_ui.dart';

import '../data/edit_result.dart';
import '../data/host_events.dart';
import '../data/providers.dart';
import '../platform/capabilities.dart';
import '../rules/edit_outcome.dart';
import 'client_state.dart';
import 'grant.dart';
import 'power.dart';
import 'tor_upstream_page.dart';
import '../device_api.g.dart';

const _wgPick = MethodChannel('chrisalexanderpop.lockin.app/wg');

class UpstreamsPage extends ConsumerStatefulWidget {
  const UpstreamsPage({super.key});

  @override
  ConsumerState<UpstreamsPage> createState() => _UpstreamsPageState();
}

class _UpstreamsPageState extends ConsumerState<UpstreamsPage> {
  UpstreamListView _view = const UpstreamListView(tunnels: []);
  String? _notice;
  StreamSubscription<Uint8List>? _states;

  @override
  void initState() {
    super.initState();
    _states = netStateEvents.stream.listen((bytes) {
      if (!mounted) return;
      setState(() => _view = upstreamsFrom(bytes));
    });
    unawaited(_load());
  }

  @override
  void dispose() {
    unawaited(_states?.cancel() ?? Future<void>.value());
    super.dispose();
  }

  Future<void> _load() async {
    final bytes = await ref.read(networkRepoProvider).state();
    if (!mounted) return;
    setState(() => _view = upstreamsFrom(bytes));
  }

  Future<void> _after(Future<EditResult> Function() change) async {
    final result = await change();
    if (!mounted) return;
    if (await leaveForEdit(context, result)) {
      if (mounted) await _load();
      return;
    }
    if (!mounted) return;
    setState(() => _notice = networkNotice(result));
    if (result.ok) await _load();
  }

  Future<void> _chooseFiles() async {
    List<WgFile> pickedFiles;
    if (PlatformCapabilities.supportsNativeFilePicker) {
      final files = await FilePicker.pickFiles(
        type: FileType.custom,
        allowedExtensions: const ['conf', 'ovpn', 'zip'],
      );
      if (!mounted || files.isEmpty) return;
      pickedFiles = [
        for (final f in files)
          WgFile(name: f.name, bytes: await f.readAsBytes()),
      ];
      if (!mounted) return;
    } else {
      List<dynamic>? files;
      try {
        files = await _wgPick.invokeMethod<List<dynamic>>('pickFiles');
      } on PlatformException {
        files = null;
      } on MissingPluginException {
        files = null;
      }
      if (!mounted || files == null) return;
      if (files.isEmpty) {
        setState(() => _notice = 'No files selected.');
        return;
      }
      pickedFiles = files
          .whereType<Map<dynamic, dynamic>>()
          .map(
            (f) => WgFile(
              name: f['name'] as String? ?? 'config',
              bytes: f['bytes'] as Uint8List? ?? Uint8List(0),
            ),
          )
          .toList();
    }
    if (pickedFiles.isEmpty) {
      setState(() => _notice = 'Selected files could not be read.');
      return;
    }
    final grant = ref.read(heldUpstreamGrantProvider).bytes;
    final repo = ref.read(networkRepoProvider);
    EditResult? lastResult;
    String? firstId;
    for (final file in pickedFiles) {
      final isOpenVpn = pickedFileIsOpenVpn(file.name, file.bytes);
      final text = String.fromCharCodes(file.bytes);
      lastResult = isOpenVpn
          ? await repo.importOpenVpn(text, grant: grant)
          : await repo.importFiles([file], grant: grant);
      if (lastResult.ok && firstId == null) {
        firstId = lastResult.tunnelId ?? file.name;
      }
      if (!lastResult.ok) break;
    }
    if (!mounted) return;
    if (lastResult != null) {
      if (lastResult.kind != null) {
        ref.read(pendingUpstreamProvider).hold('', firstId ?? '');
      }
      if (await leaveForEdit(context, lastResult)) {
        if (mounted) await _load();
        return;
      }
      if (!mounted) return;
      setState(() => _notice = networkNotice(lastResult!));
      if (lastResult.ok) {
        await _load();
      }
    }
  }

  Future<EditResult> _rename(String id, String name) async {
    final result = await ref.read(networkRepoProvider).rename(id, name);
    if (!mounted) return result;
    setState(() => _notice = networkNotice(result));
    if (result.ok) await _load();
    return result;
  }

  Future<EditResult> _update(String id, String name, String config) async {
    final grant = ref.read(heldUpstreamGrantProvider).bytes;
    final result = await ref
        .read(networkRepoProvider)
        .update(id, name, config, grant: grant);
    if (!mounted) return result;
    if (result.kind != null) {
      ref.read(pendingUpstreamProvider).hold(config, id, nextReplace: true);
    }
    if (await leaveForEdit(context, result)) {
      if (mounted) await _load();
      return result;
    }
    if (!mounted) return result;
    setState(() => _notice = networkNotice(result));
    if (result.ok) await _load();
    return result;
  }

  void _add() {
    final repo = ref.read(networkRepoProvider);
    showModalBottomSheet<void>(
      context: context,
      isScrollControlled: true,
      backgroundColor: Colors.transparent,
      builder: (sheet) => UpstreamEditorSheet(
        isAdd: true,
        onChooseFiles: () => unawaited(_chooseFiles()),
        onSave: (name, config, _, {bool openVpn = false}) async {
          Navigator.of(sheet).pop();
          final grant = ref.read(heldUpstreamGrantProvider).bytes;
          final isOpenVpn = openVpn || openVpnProfileText(config);
          await _after(
            () => isOpenVpn
                ? repo.importOpenVpn(config, grant: grant)
                : repo.importConfig(config, grant: grant),
          );
        },
        onCancel: () => Navigator.of(sheet).pop(),
      ),
    );
  }

  Future<void> _edit(String id) async {
    final repo = ref.read(networkRepoProvider);
    final tunnel = _view.tunnels.firstWhere(
      (t) => t.id == id,
      orElse: () => UpstreamRow(id: id, name: '', endpoint: '', active: false),
    );
    String config;
    try {
      config = await repo.config(id);
    } catch (_) {
      config = '';
    }
    if (!mounted) return;
    if (config.trim().isEmpty) {
      setState(
        () => _notice =
            'Could not read this upstream config. It was not changed.',
      );
      return;
    }
    unawaited(
      showModalBottomSheet<void>(
        context: context,
        isScrollControlled: true,
        backgroundColor: Colors.transparent,
        builder: (sheet) => UpstreamEditorSheet(
          isAdd: false,
          initialName: tunnel.name,
          initialConfig: config,
          onSave: (name, config, configChanged, {bool openVpn = false}) async {
            Navigator.of(sheet).pop();
            if (!configChanged) {
              await _after(() => _rename(id, name));
            } else {
              await _after(() => _update(id, name, config));
            }
          },
          onRemove: () => unawaited(
            _after(
              () => repo.remove(
                id,
                grant: ref.read(heldUpstreamGrantProvider).bytes,
              ),
            ).then(
              (_) => ref.read(heldUpstreamGrantProvider).set(Uint8List(0)),
            ),
          ),
          onCancel: () => Navigator.of(sheet).pop(),
        ),
      ),
    );
  }

  @override
  Widget build(BuildContext context) {
    return UpstreamListScreen(
      view: _view,
      notice: _notice,
      onBack: () => context.pop(),
      onActivate: (id) => unawaited(
        _after(
          () => ref
              .read(networkRepoProvider)
              .activate(id, grant: ref.read(heldUpstreamGrantProvider).bytes),
        ).then((_) => ref.read(heldUpstreamGrantProvider).set(Uint8List(0))),
      ),
      onNoUpstream: () => unawaited(
        _after(
          () => ref
              .read(networkRepoProvider)
              .deactivate(grant: ref.read(heldUpstreamGrantProvider).bytes),
        ).then((_) => ref.read(heldUpstreamGrantProvider).set(Uint8List(0))),
      ),
      onRemove: (id) => unawaited(
        _after(
          () => ref
              .read(networkRepoProvider)
              .remove(id, grant: ref.read(heldUpstreamGrantProvider).bytes),
        ).then((_) => ref.read(heldUpstreamGrantProvider).set(Uint8List(0))),
      ),
      onEdit: (id) => _edit(id),
      onAdd: _add,
      onConfigureTor: () => context.push(torUpstreamPath),
    );
  }
}

/// True when pasted or picked text is an OpenVPN profile.
bool openVpnProfileText(String config) {
  final lower = config.toLowerCase();
  return lower.contains('dev tun') ||
      lower.contains('remote ') ||
      lower.contains('proto udp') ||
      lower.contains('proto tcp') ||
      lower.contains('<tls-crypt') ||
      lower.contains('<tls-auth');
}

/// A `.ovpn` name imports as OpenVPN. A Downloads document id has no
/// extension, so the profile text is checked too. `.conf` and `.zip` stay
/// on the WireGuard import.
bool pickedFileIsOpenVpn(String name, Uint8List bytes) {
  final lower = name.toLowerCase();
  if (lower.endsWith('.ovpn')) return true;
  if (lower.endsWith('.conf') || lower.endsWith('.zip')) return false;
  if (bytes.length >= 4 &&
      bytes[0] == 0x50 &&
      bytes[1] == 0x4b &&
      bytes[2] == 0x03 &&
      bytes[3] == 0x04) {
    return false;
  }
  return openVpnProfileText(String.fromCharCodes(bytes));
}
