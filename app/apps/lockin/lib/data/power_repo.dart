import 'package:lockin_enforcer/lockin_enforcer.dart';
import 'package:lockin_proto/lockin_proto.dart';

abstract class PowerRepo {
  Future<PowerSnapshot> snapshot({int windowHours = 24});

  Future<PowerSnapshot> applyPrefs(LocalPowerPrefs prefs);

  Future<void> reset();
}

class EnforcerPowerRepo implements PowerRepo {
  EnforcerPowerRepo(this._enforcer);

  final Enforcer _enforcer;

  @override
  Future<PowerSnapshot> snapshot({int windowHours = 24}) =>
      _enforcer.powerSnapshot(windowHours);

  @override
  Future<PowerSnapshot> applyPrefs(LocalPowerPrefs prefs) =>
      _enforcer.applyLocalPowerPrefs(prefs);

  @override
  Future<void> reset() => _enforcer.resetPowerLedger();
}
