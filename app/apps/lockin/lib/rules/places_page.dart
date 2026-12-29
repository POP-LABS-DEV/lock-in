import 'dart:async';
import 'dart:io' as io;

import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

import '../data/providers.dart';
import 'decode.dart';

class PlacesPage extends ConsumerStatefulWidget {
  const PlacesPage({super.key});

  @override
  ConsumerState<PlacesPage> createState() => _PlacesPageState();
}

class _PlacesPageState extends ConsumerState<PlacesPage> {
  List<Place> _places = const [];
  bool _hasLocation = false;
  bool _hasBackgroundLocation = false;
  bool _loading = true;
  String? _error;

  @override
  void initState() {
    super.initState();
    unawaited(_load());
  }

  Future<void> _load() async {
    try {
      final bytes = await ref.read(policyRepoProvider).readBundle();
      final bundle = decodeBundle(bytes);
      final device = ref.read(deviceRepoProvider);
      final loc = await device.hasContextPermission('location');
      final bg = await device.hasContextPermission('background_location');
      if (!mounted) return;
      setState(() {
        _places = bundle.hasContext() ? [...bundle.context.places] : const [];
        _hasLocation = loc;
        _hasBackgroundLocation = bg;
        _loading = false;
        _error = null;
      });
    } catch (err) {
      if (!mounted) return;
      setState(() {
        _loading = false;
        _error = 'Could not load saved places. $err';
      });
    }
  }

  Future<void> _deletePlace(Place place) async {
    try {
      final repo = ref.read(policyRepoProvider);
      final bundle = decodeBundle(await repo.readBundle());
      final ctx = bundle.hasContext()
          ? bundle.context.deepCopy()
          : ContextConfig();
      ctx.places.removeWhere((p) => p.id == place.id);
      bundle.context = ctx;
      final res = await repo.restoreBundle(bundle.writeToBuffer());
      if (!mounted) return;
      if (!res.ok) {
        setState(() => _error = res.reason ?? 'Could not remove place.');
        return;
      }
      await _load();
    } catch (err) {
      if (!mounted) return;
      setState(() => _error = 'Could not remove place. $err');
    }
  }

  Future<void> _grantLocation() async {
    final device = ref.read(deviceRepoProvider);
    String? fault;
    if (io.Platform.isLinux) {
      final granted = await device.setLocationPermission(true);
      if (!mounted) return;
      final status = await device.locationStatus();
      if (!mounted) return;
      if (!granted || !status.granted) {
        final detail = status.detail.trim();
        fault = detail.isEmpty
            ? 'Could not turn on location for this computer.'
            : detail;
      } else if (!status.geoclueAvailable) {
        final detail = status.detail.trim();
        fault = detail.isEmpty
            ? 'GeoClue2 is not running. Lock-In uses it locally on this computer for Places and geofence rules.'
            : detail;
      }
    } else {
      final result = await device.openPermission('location');
      if (!mounted) return;
      if (!result.ok) {
        fault = result.reason ?? 'Could not open location settings.';
      }
    }
    await _load();
    if (!mounted || fault == null) return;
    setState(() => _error = fault);
  }

  Future<void> _openEditor([Place? place]) async {
    final path = place == null
        ? '/rules/places/edit'
        : '/rules/places/edit?id=${Uri.encodeQueryComponent(place.id)}';
    await context.push(path);
    await _load();
  }

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    return LockinScaffold(
      title: 'Saved Places',
      onBack: () => context.pop(),
      footer: LockinButton(
        label: 'Add Place',
        onPressed: () => unawaited(_openEditor()),
      ),
      body: _loading
          ? Center(
              child: Text('Loading places…', style: LockinType.body(palette)),
            )
          : ListView(
              padding: const EdgeInsets.fromLTRB(16, 12, 16, 24),
              children: [
                if (_error != null) ...[
                  NoticeBanner(message: _error!, tone: NoticeTone.warning),
                  const SizedBox(height: 12),
                ],
                if (!_hasLocation) ...[
                  const NoticeBanner(
                    tone: NoticeTone.warning,
                    message: 'Grant location access so Lock-In can detect when you arrive at or leave a saved place.',
                  ),
                  const SizedBox(height: 8),
                  LockinButton(
                    label: 'Grant Location Permission',
                    kind: LockinButtonKind.secondary,
                    onPressed: () => unawaited(_grantLocation()),
                  ),
                  const SizedBox(height: 12),
                ] else if (!io.Platform.isLinux && !_hasBackgroundLocation) ...[
                  const NoticeBanner(
                    tone: NoticeTone.info,
                    message: 'Allow all-the-time location so geofence rules and gym visit timers stay accurate while the app is closed.',
                  ),
                  const SizedBox(height: 8),
                  LockinButton(
                    label: 'Allow Background Location',
                    kind: LockinButtonKind.secondary,
                    onPressed: () async {
                      await ref
                          .read(deviceRepoProvider)
                          .openPermission('background_location');
                      await _load();
                    },
                  ),
                  const SizedBox(height: 12),
                ],
                if (_places.isEmpty)
                  LockinCard(
                    child: Text(
                      'No saved places yet. Add places like Gym, Home, or Office to combine location with schedules or daily visit goals.',
                      style: LockinType.body(palette),
                    ),
                  )
                else
                  LockinGroup(
                    children: [
                      for (final place in _places)
                        GroupRow(
                          icon: Icons.place_outlined,
                          tone: LockinTone.accent,
                          title: place.name.isEmpty ? place.id : place.name,
                          subtitle:
                              '${place.radiusMeters}m radius · ${place.latitude.toStringAsFixed(4)}, ${place.longitude.toStringAsFixed(4)}',
                          trailing: IconButton(
                            icon: const Icon(Icons.delete_outline_rounded),
                            tooltip: 'Remove place',
                            onPressed: () => unawaited(_deletePlace(place)),
                          ),
                          onTap: () => unawaited(_openEditor(place)),
                        ),
                    ],
                  ),
              ],
            ),
    );
  }
}
