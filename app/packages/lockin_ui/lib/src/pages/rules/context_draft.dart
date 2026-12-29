/// Extension ID for Lock-In's built-in on-device context signals.
const contextExtensionId = 'lockin.builtin.context';

const signalInsidePlace = 'inside_place';
const signalPlaceDwellMinutesToday = 'place_dwell_minutes_today';
const signalNetworkConnected = 'network_connected';
const signalUnknownWifi = 'unknown_wifi';
const signalNetworkOffline = 'network_offline';
const signalBluetoothConnected = 'bluetooth_connected';

/// How a Location condition matches selected saved places.
enum LocationRuleMode {
  /// Block while inside any selected place.
  insideAny,

  /// Block while outside all selected places (e.g. "must be at the gym").
  outsideAll,

  /// Block until accumulated daily dwell at any selected place reaches [RuleDraft.locationDwellMinutes].
  dwellGoal,
}

/// How a Network condition matches selected Wi-Fi / Cellular networks.
enum NetworkRuleMode {
  /// Block while connected to any selected network.
  onAny,

  /// Block while not connected to any selected network.
  notOnAny,
}

/// How a Bluetooth condition matches selected bonded devices.
enum BluetoothRuleMode {
  /// Block while connected to any selected device.
  connectedAny,

  /// Block while disconnected from all selected devices (e.g. car-only audio).
  disconnectedAll,
}

class ContextPlaceOption {
  const ContextPlaceOption({
    required this.id,
    required this.name,
    required this.radiusMeters,
  });

  final String id;
  final String name;
  final int radiusMeters;
}

class ContextNetworkOption {
  const ContextNetworkOption({
    required this.id,
    required this.name,
    this.subtitle = '',
    this.isCellular = false,
  });

  final String id;
  final String name;
  final String subtitle;
  final bool isCellular;
}

class ContextBluetoothOption {
  const ContextBluetoothOption({
    required this.id,
    required this.name,
    this.address = '',
  });

  final String id;
  final String name;
  final String address;
}
