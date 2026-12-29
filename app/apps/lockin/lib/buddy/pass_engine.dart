import 'dart:typed_data';

import 'package:lockin_enforcer/lockin_enforcer.dart';
import 'package:lockin_proto/lockin_proto.dart';

/// Night pass engine. Eligibility, budget, and lease minting run in the Rust core.
///
/// The buddy ledger has no other route to a pass. A refused lease throws.
abstract class PassEngine {
  Future<PassEligibility> eligibility(String planId);

  /// [buddyProof] is a signed LBP1 proof. Empty means the offline path, with [offlineTyped].
  Future<PassLease> requestLease({
    required String planId,
    required Uint8List buddyProof,
    required int requestedMinutes,
    required String reason,
    String offlineTyped = '',
  });

  Future<List<PassLease>> activeLeases();
}

/// The production engine: the Rust core behind the enforcer channel.
class EnforcerPassEngine implements PassEngine {
  EnforcerPassEngine(this._enforcer);

  final Enforcer _enforcer;

  @override
  Future<PassEligibility> eligibility(String planId) {
    return _enforcer.passCheckEligibility(planId);
  }

  @override
  Future<PassLease> requestLease({
    required String planId,
    required Uint8List buddyProof,
    required int requestedMinutes,
    required String reason,
    String offlineTyped = '',
  }) {
    return _enforcer.passRequestLease(
      planId: planId,
      buddyProof: buddyProof,
      requestedMinutes: requestedMinutes,
      reason: reason,
      offlineTyped: offlineTyped,
    );
  }

  @override
  Future<List<PassLease>> activeLeases() => _enforcer.passActiveLeases();
}
