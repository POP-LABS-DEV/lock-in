import 'dart:async';
import 'dart:io';

import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

import '../data/providers.dart';
import '../device/linux_device_api.dart';
import 'settings_page.dart';

const blockSolidArgb = 0xFF4A148C;

/// First saved photo, when it is a file on this computer.
///
/// Linux stores the picker path. Android stores an opaque id in the enforcer
/// directory, which this preview cannot open.
ImageProvider? blockScreenPreviewPhoto(String id) {
  if (id.isEmpty) return null;
  final path = id.startsWith('file://') ? Uri.parse(id).toFilePath() : id;
  if (!path.startsWith('/')) return null;
  final file = File(path);
  if (!file.existsSync()) return null;
  return FileImage(file);
}

LockinSettings withBlockScreen(
  LockinSettings current,
  BlockScreenAppearance look,
) {
  return current.deepCopy()..blockScreen = look;
}

List<String> blockPhotoIds(BlockScreenAppearance look) {
  if (look.imageIds.isNotEmpty) return look.imageIds.toList();
  if (look.imageId.isNotEmpty) return [look.imageId];
  return const [];
}

BlockLookValue lookValue(BlockScreenAppearance look) {
  final photos = blockPhotoIds(look);
  if (look.style == BlockScreenStyle.BLOCK_SCREEN_STYLE_IMAGE &&
      photos.isNotEmpty) {
    return _value(look, BlockLookKind.image, photos);
  }
  if (look.style == BlockScreenStyle.BLOCK_SCREEN_STYLE_SOLID &&
      look.colors.isNotEmpty) {
    return _value(look, BlockLookKind.solid, photos);
  }
  if (look.style == BlockScreenStyle.BLOCK_SCREEN_STYLE_UNSPECIFIED &&
      look.themeId.isNotEmpty) {
    return _value(look, BlockLookKind.theme, photos);
  }
  return _value(look, BlockLookKind.fallback, photos);
}

BlockLookValue _value(
  BlockScreenAppearance look,
  BlockLookKind kind,
  List<String> photos,
) {
  return BlockLookValue(
    kind: kind,
    themeId: look.themeId,
    imageIds: photos,
    cycleSeconds: look.cycleSeconds,
    message: look.message,
    showClock: look.showClock,
    showStats: look.showStats,
    showSource: look.showSource,
  );
}

/// Keeps the line, the switches, and the photo set when the fill changes.
BlockScreenAppearance withLook(
  BlockScreenAppearance current,
  BlockScreenAppearance look,
) {
  final next = look.deepCopy()
    ..message = current.message
    ..showClock = current.showClock
    ..showStats = current.showStats
    ..showSource = current.showSource
    ..cycleSeconds = current.cycleSeconds;
  final photos = blockPhotoIds(current);
  next.imageIds
    ..clear()
    ..addAll(photos);
  if (next.style == BlockScreenStyle.BLOCK_SCREEN_STYLE_IMAGE) {
    if (next.imageId.isEmpty && photos.isNotEmpty) next.imageId = photos.first;
  } else {
    // image_ids stay so Photos can come back. image_id would paint on the default fill.
    next.imageId = '';
  }
  return next;
}

BlockScreenAppearance withPhotos(
  BlockScreenAppearance current,
  List<String> ids, {
  int? cycleSeconds,
}) {
  final photos = ids.take(blockPhotoCap).toList();
  final next = current.deepCopy()
    ..style = photos.isEmpty
        ? BlockScreenStyle.BLOCK_SCREEN_STYLE_UNSPECIFIED
        : BlockScreenStyle.BLOCK_SCREEN_STYLE_IMAGE
    ..imageId = photos.isEmpty ? '' : photos.first
    ..themeId = photos.isEmpty ? '' : current.themeId
    ..cycleSeconds = photos.length < 2
        ? 0
        : (cycleSeconds ?? current.cycleSeconds);
  next.colors.clear();
  next.imageIds
    ..clear()
    ..addAll(photos);
  if (photos.isEmpty) next.themeId = '';
  return next;
}

class BlockScreenPage extends ConsumerStatefulWidget {
  const BlockScreenPage({super.key});

  @override
  ConsumerState<BlockScreenPage> createState() => _BlockScreenPageState();
}

class _BlockScreenPageState extends ConsumerState<BlockScreenPage> {
  LockinSettings? _settings;
  String? _fault;
  final _message = TextEditingController();

  @override
  void initState() {
    super.initState();
    unawaited(_load());
  }

  @override
  void dispose() {
    _message.dispose();
    super.dispose();
  }

  Future<void> _load() async {
    try {
      final bytes = await ref.read(policyRepoProvider).readBundle();
      final bundle = PolicyBundle.fromBuffer(bytes);
      if (!mounted) return;
      final settings = bundle.hasSettings()
          ? bundle.settings
          : LockinSettings();
      setState(() {
        _settings = settings;
        _fault = null;
      });
      _showMessage(settings);
    } catch (_) {
      if (!mounted) return;
      setState(() => _fault = 'Could not read the block screen.');
    }
  }

  void _showMessage(LockinSettings settings) {
    final written = settings.hasBlockScreen()
        ? settings.blockScreen.message
        : '';
    if (_message.text != written) _message.text = written;
  }

  BlockScreenAppearance get _look {
    final settings = _settings;
    if (settings == null || !settings.hasBlockScreen()) {
      return BlockScreenAppearance();
    }
    return settings.blockScreen;
  }

  Future<void> _save(BlockScreenAppearance look) async {
    final current = _settings;
    if (current == null) return;
    final next = withBlockScreen(current, look);
    final result = await ref
        .read(policyRepoProvider)
        .applySettings(next.writeToBuffer());
    if (!mounted) return;
    if (!result.ok) {
      setState(() => _fault = result.reason ?? 'Could not save.');
      return;
    }
    setState(() {
      _settings = next;
      _fault = null;
    });
  }

  Future<void> _fill(BlockScreenAppearance look) async {
    await _save(withLook(_look, look));
  }

  Future<void> _addPhotos() async {
    final picked = await defaultDeviceApi().pickBlockScreenImages();
    if (!mounted || picked.isEmpty) return;
    final photos = [...blockPhotoIds(_look), ...picked];
    final unique = <String>[];
    for (final id in photos) {
      if (id.isEmpty || unique.contains(id)) continue;
      unique.add(id);
      if (unique.length == blockPhotoCap) break;
    }
    final cycle = _look.cycleSeconds == 0 && unique.length > 1
        ? 15
        : _look.cycleSeconds;
    await _save(withPhotos(_look, unique, cycleSeconds: cycle));
  }

  Future<void> _remove(String id) async {
    final photos = [...blockPhotoIds(_look)]..remove(id);
    await _save(withPhotos(_look, photos));
    if (!mounted) return;
    await defaultDeviceApi().dropBlockScreenImage(id);
  }

  Future<void> _messageDone() async {
    final written = blockMessage(_message.text);
    if (written == _look.message) return;
    if (_message.text != written) _message.text = written;
    final next = _look.deepCopy()..message = written;
    await _save(next);
  }

  Future<void> _flag({bool? clock, bool? stats, bool? source}) async {
    final next = _look.deepCopy();
    if (clock != null) next.showClock = clock;
    if (stats != null) next.showStats = stats;
    if (source != null) next.showSource = source;
    await _save(next);
  }

  @override
  Widget build(BuildContext context) {
    final settings = _settings;
    final fault = _fault;
    if (settings == null) {
      return LockinScaffold(
        title: 'Block screen',
        onBack: () => settingsBack(context),
        body: Center(
          child: Text(
            fault ?? 'Reading this phone.',
            style: LockinType.body(LockinPalette.of(context)),
          ),
        ),
      );
    }
    final look = _look;
    final photos = blockPhotoIds(look);
    final solid = look.colors.isEmpty
        ? const Color(blockSolidArgb)
        : Color(look.colors.first);
    return BlockLookScreen(
      value: lookValue(look),
      messageController: _message,
      previewPhoto: photos.isEmpty
          ? null
          : blockScreenPreviewPhoto(photos.first),
      solidColor: solid,
      onBack: () => settingsBack(context),
      onDefault: () => unawaited(_fill(BlockScreenAppearance())),
      onSolid: () => unawaited(
        _fill(
          BlockScreenAppearance(
            style: BlockScreenStyle.BLOCK_SCREEN_STYLE_SOLID,
            colors: const [blockSolidArgb],
          ),
        ),
      ),
      onTheme: (id) => unawaited(_fill(BlockScreenAppearance(themeId: id))),
      onChooseImage: () {
        if (photos.isEmpty) {
          unawaited(_addPhotos());
          return;
        }
        unawaited(_save(withPhotos(look, photos)));
      },
      onAddPhotos: () => unawaited(_addPhotos()),
      onRemoveImage: (id) => unawaited(_remove(id)),
      onCycleSeconds: (seconds) =>
          unawaited(_save(look.deepCopy()..cycleSeconds = seconds)),
      onMessageDone: () => unawaited(_messageDone()),
      onClock: (on) => unawaited(_flag(clock: on)),
      onStats: (on) => unawaited(_flag(stats: on)),
      onSource: (on) => unawaited(_flag(source: on)),
    );
  }
}
