import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_riverpod/misc.dart' show Override;
import 'package:lockin_enforcer/lockin_enforcer.dart';

import '../device/linux_device_api.dart';
import '../device_api.g.dart';
import '../enforcer_provider.dart';
import '../relay/devices.dart';
import 'commitment_repo.dart';
import 'device_repo.dart';
import 'health_repo.dart';
import 'link_repo.dart';
import 'network_repo.dart';
import 'policy_repo.dart';
import 'power_repo.dart';

/// Non-commitment defaults are live enforcer/device wrappers. Commitment always
/// goes through the enforcer (Rust/FFI). [liveRepoOverrides] is what `main`
/// installs with the session's [DeviceLink]; tests override every provider
/// with a fake.
final deviceApiProvider = Provider<DeviceApi>((ref) => defaultDeviceApi());

final policyRepoProvider = Provider<PolicyRepo>(
  (ref) => EnforcerPolicyRepo(ref.watch(enforcerProvider)),
);

final networkRepoProvider = Provider<NetworkRepo>(
  (ref) => DeviceNetworkRepo(ref.watch(deviceApiProvider)),
);

final deviceRepoProvider = Provider<DeviceRepo>(
  (ref) => HostDeviceRepo(ref.watch(deviceApiProvider)),
);

final linkRepoProvider = Provider<LinkRepo>(
  (ref) => HostLinkRepo(ref.watch(deviceApiProvider)),
);

final commitmentRepoProvider = Provider<CommitmentRepo>(
  (ref) => EnforcerCommitmentRepo(ref.watch(enforcerProvider)),
);

final healthRepoProvider = Provider<HealthRepo>(
  (ref) => EnforcerHealthRepo(ref.watch(enforcerProvider)),
);

final powerRepoProvider = Provider<PowerRepo>(
  (ref) => EnforcerPowerRepo(ref.watch(enforcerProvider)),
);

List<Override> liveRepoOverrides(Enforcer enforcer, {DeviceLink? deviceLink}) {
  final device = defaultDeviceApi();
  return [
    deviceApiProvider.overrideWithValue(device),
    policyRepoProvider.overrideWithValue(
      EnforcerPolicyRepo(enforcer, deviceLink: deviceLink),
    ),
    networkRepoProvider.overrideWithValue(DeviceNetworkRepo(device)),
    deviceRepoProvider.overrideWithValue(HostDeviceRepo(device)),
    linkRepoProvider.overrideWithValue(HostLinkRepo(device)),
    commitmentRepoProvider.overrideWithValue(
      EnforcerCommitmentRepo(enforcer, deviceLink: deviceLink),
    ),
    healthRepoProvider.overrideWithValue(EnforcerHealthRepo(enforcer)),
    powerRepoProvider.overrideWithValue(EnforcerPowerRepo(enforcer)),
  ];
}
