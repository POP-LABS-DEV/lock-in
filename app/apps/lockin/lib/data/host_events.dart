import 'dart:async';
import 'dart:typed_data';

import 'package:lockin_enforcer/lockin_enforcer.dart';
import 'package:lockin_proto/lockin_proto.dart';

import '../buddy/session.dart';
import '../device/linux_device_api.dart';
import '../device_api.g.dart';
import '../rules/driving_limit_lookup.dart';
import 'lockin_log.dart';

final bundleEvents = StreamController<Uint8List>.broadcast();
final tamperEvents = StreamController<Uint8List>.broadcast();
final sensorEvents = StreamController<Uint8List>.broadcast();
final netStateEvents = StreamController<Uint8List>.broadcast();
final linkEvents = StreamController<Uint8List>.broadcast();
final askRouteEvents = StreamController<String>.broadcast();
final heldInstallEvents = StreamController<HeldInstall>.broadcast();
final syncStatusEvents = StreamController<SyncStatusEvent>.broadcast();
final updateProgressEvents = StreamController<UpdateProgressEvent>.broadcast();

class UpdateProgressEvent {
  const UpdateProgressEvent({
    required this.stage,
    required this.progress,
    required this.message,
  });

  final String stage;
  final double progress;
  final String message;
}

class HeldInstall {
  const HeldInstall(this.appId, this.label);

  final String appId;
  final String label;
}

bool _bound = false;

/// Registers the host-to-Flutter channels. Safe to call more than once.
void bindHostEvents() {
  if (_bound) return;
  _bound = true;
  if (isDesktopHost) {
    unawaited(_watchDesktopDaemonEvents());
    LockinLog.event(operation: 'host_events_bind_desktop', outcome: 'success');
    return;
  }
  EnforcerEvents.setUp(_EnforcerBridge());
  DeviceEvents.setUp(_DeviceBridge());
  bundleEvents.stream.listen((bundle) {
    if (bundle.isNotEmpty) {
      LockinLog.measure(
        'host_push_bundle',
        () => defaultDeviceApi().pushBundle(bundle),
      );
    }
  });
  LockinLog.event(operation: 'host_events_bind', outcome: 'success');
}

Future<void> _watchDesktopDaemonEvents() async {
  while (true) {
    try {
      final stream = DesktopDaemonClient.instance.watchEvents();
      await for (final ev in stream) {
        switch (ev.whichEvent()) {
          case WatchEventsResponse_Event.bundle:
            bundleEvents.add(Uint8List.fromList(ev.bundle));
          case WatchEventsResponse_Event.tamper:
            tamperEvents.add(Uint8List.fromList(ev.tamper));
          case WatchEventsResponse_Event.sensor:
            sensorEvents.add(Uint8List.fromList(ev.sensor));
          case WatchEventsResponse_Event.heldInstall:
            if (ev.heldInstall.appId.isNotEmpty) {
              heldInstallEvents.add(
                HeldInstall(ev.heldInstall.appId, ev.heldInstall.label),
              );
            }
          case WatchEventsResponse_Event.netState:
            netStateEvents.add(Uint8List.fromList(ev.netState));
          case WatchEventsResponse_Event.link:
            linkEvents.add(Uint8List.fromList(ev.link));
          case WatchEventsResponse_Event.askRoute:
            final route = ev.askRoute;
            if (route == '/buddy/ask' || route.startsWith('/rules/classify?')) {
              askRouteEvents.add(route);
            }
          case WatchEventsResponse_Event.syncStatus:
            syncStatusEvents.add(ev.syncStatus);
          case WatchEventsResponse_Event.drivingLimit:
          case WatchEventsResponse_Event.trayState:
          case WatchEventsResponse_Event.overlayCommand:
          case WatchEventsResponse_Event.notSet:
            break;
        }
      }
    } catch (_) {
      await Future<void>.delayed(const Duration(seconds: 2));
    }
  }
}

class _EnforcerBridge extends EnforcerEvents {
  @override
  void onBundle(Uint8List bundle) => bundleEvents.add(bundle);

  @override
  void onTamper(Uint8List tamper) => tamperEvents.add(tamper);

  @override
  void onSensor(Uint8List sensor) => sensorEvents.add(sensor);

  @override
  void onHeldInstall(String appId, String label) {
    if (appId.isEmpty) return;
    heldInstallEvents.add(HeldInstall(appId, label));
  }

  @override
  void onDrivingLimitNeeded(
    double latitude,
    double longitude,
    double bearingDeg,
  ) {
    unawaited(
      lookupDrivingLimit(
        latitude: latitude,
        longitude: longitude,
        bearingDeg: bearingDeg,
      ),
    );
  }

  @override
  void onCompanionSignalsChanged() {
    final post = onCompanionSignalsPosted;
    if (post != null) post();
  }
}

class _DeviceBridge extends DeviceEvents {
  @override
  void onNetState(Uint8List state) => netStateEvents.add(state);

  @override
  void onLink(Uint8List link) => linkEvents.add(link);

  @override
  void onAskRoute(String route) {
    if (route == '/buddy/ask' || route.startsWith('/rules/classify?')) {
      askRouteEvents.add(route);
    }
  }

  @override
  void onUpdateProgress(String stage, double progress, String message) {
    updateProgressEvents.add(
      UpdateProgressEvent(stage: stage, progress: progress, message: message),
    );
  }
}
