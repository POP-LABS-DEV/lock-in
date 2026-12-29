import 'dart:async';
import 'dart:convert';
import 'dart:io' as io;

import 'package:flutter/material.dart';
import 'package:flutter_map/flutter_map.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:latlong2/latlong.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

import '../data/providers.dart';
import '../device_api.g.dart';
import 'decode.dart';

const _archGeoclueHint =
    'On Arch, install GeoClue2 and start it: sudo pacman -S geoclue && sudo systemctl enable --now geoclue.service';

/// Concrete reason a Linux location read failed.
String linuxLocationDiagnostic({
  required bool granted,
  required bool geoclueAvailable,
  required String detail,
}) {
  final note = detail.trim();
  if (!geoclueAvailable) {
    if (note.isEmpty) {
      return 'GeoClue2 is not running. Lock-In uses it locally on this computer for Places and geofence rules. $_archGeoclueHint';
    }
    final lower = note.toLowerCase();
    if (lower.contains('pacman') || lower.contains('geoclue.service')) {
      return note;
    }
    return '$note $_archGeoclueHint';
  }
  if (!granted) {
    return 'Desktop location permission is off. Grant it to use this computer for Places.';
  }
  // Status text is not a failure. A missing fix still needs a real reason.
  if (note.isEmpty || note == 'Location is allowed.') {
    return 'Could not read the current location.';
  }
  return note;
}

class PlaceEditPage extends ConsumerStatefulWidget {
  const PlaceEditPage({super.key, this.placeId});

  final String? placeId;

  @override
  ConsumerState<PlaceEditPage> createState() => _PlaceEditPageState();
}

class _PlaceEditPageState extends ConsumerState<PlaceEditPage> {
  final _nameController = TextEditingController();
  final _searchController = TextEditingController();

  LatLng _center = const LatLng(43.6532, -79.3832);
  int _radiusMeters = 200;
  bool _saving = false;
  bool _searching = false;
  String? _error;
  List<({String label, LatLng point})> _results = const [];

  @override
  void initState() {
    super.initState();
    unawaited(_load());
  }

  @override
  void dispose() {
    _nameController.dispose();
    _searchController.dispose();
    super.dispose();
  }

  Future<void> _load() async {
    try {
      final bundle = decodeBundle(
        await ref.read(policyRepoProvider).readBundle(),
      );
      final id = widget.placeId;
      if (id != null && id.isNotEmpty && bundle.hasContext()) {
        final match = bundle.context.places
            .where((p) => p.id == id)
            .firstOrNull;
        if (match != null && mounted) {
          setState(() {
            _nameController.text = match.name;
            _center = LatLng(match.latitude, match.longitude);
            _radiusMeters = match.radiusMeters.clamp(50, 5000);
          });
          return;
        }
      }
      final fix = await ref.read(deviceRepoProvider).currentLocation();
      if (fix != null && mounted) {
        setState(() => _center = LatLng(fix.latitude, fix.longitude));
      }
    } catch (_) {
      // Fall back to default center.
    }
  }

  Future<bool> _confirmDesktopLocation() async {
    final allow = await showDialog<bool>(
      context: context,
      builder: (dialogContext) {
        return AlertDialog(
          title: const Text('Location Permission'),
          content: const Text(
            'Lock-In uses GeoClue2 locally on this computer for Places and geofence rules. Grant desktop location permission?',
          ),
          actions: [
            TextButton(
              onPressed: () => Navigator.of(dialogContext).pop(false),
              child: const Text('Not Now'),
            ),
            TextButton(
              onPressed: () => Navigator.of(dialogContext).pop(true),
              child: const Text('Grant'),
            ),
          ],
        );
      },
    );
    return allow ?? false;
  }

  Future<void> _useCurrentLocation() async {
    final device = ref.read(deviceRepoProvider);
    final granted = await device.hasContextPermission('location');
    if (!granted) {
      if (io.Platform.isLinux) {
        final allow = await _confirmDesktopLocation();
        if (!mounted || !allow) {
          if (mounted && !allow) {
            setState(() => _error = 'Desktop location permission is off.');
          }
          return;
        }
        await device.setLocationPermission(true);
        if (!mounted) return;
      } else {
        await device.openPermission('location');
      }
    }
    LocationFix? fix;
    try {
      fix = await device.currentLocation();
    } catch (_) {
      fix = null;
    }
    if (!mounted) return;
    if (fix == null) {
      if (io.Platform.isLinux) {
        final status = await device.locationStatus();
        if (!mounted) return;
        setState(
          () => _error = linuxLocationDiagnostic(
            granted: status.granted,
            geoclueAvailable: status.geoclueAvailable,
            detail: status.detail,
          ),
        );
        return;
      }
      setState(
        () => _error = 'Could not read current location. Check GPS and location permission.',
      );
      return;
    }
    final pt = LatLng(fix.latitude, fix.longitude);
    setState(() {
      _center = pt;
      _error = null;
    });
  }

  Future<void> _searchAddress() async {
    final query = _searchController.text.trim();
    if (query.isEmpty) return;
    setState(() {
      _searching = true;
      _error = null;
    });
    try {
      final uri = Uri.https('nominatim.openstreetmap.org', '/search', {
        'q': query,
        'format': 'json',
        'limit': '5',
      });
      final client = io.HttpClient()
        ..userAgent = io.Platform.isLinux
            ? 'LockIn/2.0 (Linux)'
            : 'LockIn/2.0 (Android)';
      try {
        final req = await client.getUrl(uri);
        final res = await req.close().timeout(const Duration(seconds: 8));
        final body = await res.transform(utf8.decoder).join();
        final decoded = jsonDecode(body);
        final found = <({String label, LatLng point})>[];
        if (decoded is List) {
          for (final item in decoded) {
            if (item is! Map) continue;
            final lat = double.tryParse('${item['lat']}');
            final lon = double.tryParse('${item['lon']}');
            final name = '${item['display_name'] ?? ''}'.trim();
            if (lat != null && lon != null && name.isNotEmpty) {
              found.add((label: name, point: LatLng(lat, lon)));
            }
          }
        }
        if (!mounted) return;
        setState(() {
          _results = found;
          _searching = false;
          if (found.isEmpty) _error = 'No places matched "$query".';
        });
      } finally {
        client.close();
      }
    } catch (err) {
      if (!mounted) return;
      setState(() {
        _searching = false;
        _error = 'Search failed. Tap the map or use current location instead.';
      });
    }
  }

  Future<void> _save() async {
    final name = _nameController.text.trim();
    if (name.isEmpty) {
      setState(() => _error = 'Enter a name for this place (e.g. Gym).');
      return;
    }
    setState(() {
      _saving = true;
      _error = null;
    });
    try {
      final repo = ref.read(policyRepoProvider);
      final bundle = decodeBundle(await repo.readBundle());
      final ctx = bundle.hasContext()
          ? bundle.context.deepCopy()
          : ContextConfig();
      final id = (widget.placeId != null && widget.placeId!.isNotEmpty)
          ? widget.placeId!
          : 'place-${DateTime.now().millisecondsSinceEpoch}';
      final updated = Place(
        id: id,
        name: name,
        latitude: _center.latitude,
        longitude: _center.longitude,
        radiusMeters: _radiusMeters.clamp(50, 5000),
      );
      final idx = ctx.places.indexWhere((p) => p.id == id);
      if (idx >= 0) {
        ctx.places[idx] = updated;
      } else {
        ctx.places.add(updated);
      }
      bundle.context = ctx;
      final res = await repo.restoreBundle(bundle.writeToBuffer());
      if (!mounted) return;
      if (!res.ok) {
        setState(() {
          _saving = false;
          _error = res.reason ?? 'Could not save place.';
        });
        return;
      }
      context.pop();
    } catch (err) {
      if (!mounted) return;
      setState(() {
        _saving = false;
        _error = 'Could not save place. $err';
      });
    }
  }

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    return LockinScaffold(
      title: widget.placeId == null ? 'Add Place' : 'Edit Place',
      onBack: () => context.pop(),
      footer: LockinButton(
        label: _saving ? 'Saving…' : 'Save Place',
        onPressed: _saving ? null : () => unawaited(_save()),
      ),
      body: ListView(
        padding: const EdgeInsets.fromLTRB(16, 12, 16, 24),
        children: [
          if (_error != null) ...[
            NoticeBanner(message: _error!, tone: NoticeTone.warning),
            const SizedBox(height: 12),
          ],
          LockinTextField(
            controller: _nameController,
            label: 'Place name',
            hint: 'Gym, Office, Home…',
            minLines: 1,
            maxLines: 1,
          ),
          const SizedBox(height: 12),
          Row(
            children: [
              Expanded(
                child: LockinTextField(
                  controller: _searchController,
                  label: 'Search address',
                  hint: 'Search street or landmark',
                  minLines: 1,
                  maxLines: 1,
                  onSubmitted: (_) => unawaited(_searchAddress()),
                ),
              ),
              const SizedBox(width: 8),
              LockinButton(
                label: _searching ? '…' : 'Search',
                kind: LockinButtonKind.secondary,
                onPressed: _searching
                    ? null
                    : () => unawaited(_searchAddress()),
              ),
            ],
          ),
          if (_results.isNotEmpty) ...[
            const SizedBox(height: 8),
            LockinGroup(
              children: [
                for (final item in _results)
                  GroupRow(
                    icon: Icons.place_outlined,
                    title: item.label,
                    onTap: () {
                      setState(() {
                        _center = item.point;
                        _results = const [];
                      });
                    },
                  ),
              ],
            ),
          ],
          const SizedBox(height: 12),
          ClipRRect(
            key: const ValueKey('place-map'),
            borderRadius: BorderRadius.circular(14),
            child: SizedBox(
              height: 280,
              child: Stack(
                children: [
                  _PlaceMap(
                    key: ValueKey(
                      '${_center.latitude.toStringAsFixed(5)},${_center.longitude.toStringAsFixed(5)}',
                    ),
                    center: _center,
                    radiusMeters: _radiusMeters,
                    onTap: (point) => setState(() => _center = point),
                  ),
                  const Positioned(
                    right: 8,
                    bottom: 6,
                    child: Text(
                      '© OpenStreetMap contributors',
                      style: TextStyle(
                        fontSize: 11,
                        color: Color(0xFF1A1B1E),
                        backgroundColor: Color(0xCCFFFFFF),
                      ),
                    ),
                  ),
                ],
              ),
            ),
          ),
          const SizedBox(height: 10),
          LockinButton(
            label: 'Use Current Location',
            kind: LockinButtonKind.secondary,
            onPressed: () => unawaited(_useCurrentLocation()),
          ),
          const SizedBox(height: 14),
          Row(
            children: [
              Expanded(
                child: Text('Geofence radius', style: LockinType.body(palette)),
              ),
              Text(
                '$_radiusMeters m',
                style: LockinType.title(palette)
                    .copyWith(color: palette.accent),
              ),
            ],
          ),
          Slider(
            value: _radiusMeters.toDouble(),
            min: 50,
            max: 2000,
            divisions: 39,
            label: '$_radiusMeters m',
            onChanged: (v) =>
                setState(() => _radiusMeters = (v / 50).round() * 50),
          ),
          Text(
            'Tap anywhere on the map to move the pin. Coordinates: ${_center.latitude.toStringAsFixed(5)}, ${_center.longitude.toStringAsFixed(5)}',
            style: LockinType.small(palette),
          ),
        ],
      ),
    );
  }
}

/// Street map for one pin.
///
/// A new center builds a new map. Moving the old camera pruned the visible
/// tiles, aborted their downloads, and left the empty map background.
class _PlaceMap extends StatefulWidget {
  const _PlaceMap({
    super.key,
    required this.center,
    required this.radiusMeters,
    required this.onTap,
  });

  final LatLng center;
  final int radiusMeters;
  final ValueChanged<LatLng> onTap;

  @override
  State<_PlaceMap> createState() => _PlaceMapState();
}

class _PlaceMapState extends State<_PlaceMap> {
  final NetworkTileProvider _tiles = NetworkTileProvider(
    abortObsoleteRequests: false,
    cachingProvider: const DisabledMapCachingProvider(),
  );

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    return FlutterMap(
      options: MapOptions(
        initialCenter: widget.center,
        initialZoom: 16,
        keepAlive: true,
        backgroundColor: palette.surface,
        onTap: (_, point) => widget.onTap(point),
      ),
      children: [
        TileLayer(
          urlTemplate: 'https://tile.openstreetmap.org/{z}/{x}/{y}.png',
          userAgentPackageName: 'chrisalexanderpop.lockin.app',
          tileDisplay: const TileDisplay.instantaneous(),
          evictErrorTileStrategy: EvictErrorTileStrategy.notVisible,
          tileProvider: _tiles,
        ),
        CircleLayer(
          circles: [
            CircleMarker(
              point: widget.center,
              radius: widget.radiusMeters.toDouble(),
              useRadiusInMeter: true,
              color: palette.accent.withValues(alpha: 0.2),
              borderColor: palette.accent,
              borderStrokeWidth: 2,
            ),
          ],
        ),
        MarkerLayer(
          markers: [
            Marker(
              point: widget.center,
              width: 40,
              height: 40,
              child: Icon(Icons.location_pin, color: palette.accent, size: 36),
            ),
          ],
        ),
      ],
    );
  }
}
