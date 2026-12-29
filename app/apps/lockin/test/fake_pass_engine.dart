import 'package:fixnum/fixnum.dart';
import 'package:flutter/services.dart';
import 'package:lockin/buddy/pass_engine.dart';
import 'package:lockin_proto/lockin_proto.dart';

/// Stands in for the Rust pass engine. Mints a lease at [nowMs] and records
/// what the ledger asked for. Rust proves the real rules; these tests prove the
/// ledger delegates instead of counting passes itself.
class FakePassEngine implements PassEngine {
  FakePassEngine({this.nowMs = 0, this.refusal});

  int nowMs;

  /// A refusal token, such as `no_approval`. It surfaces as a CoreException.
  String? refusal;

  final requested =
      <({String planId, int minutes, bool proved, String offlineTyped})>[];
  final leases = <PassLease>[];
  int _next = 1;

  @override
  Future<PassEligibility> eligibility(String planId) async {
    final blocked = refusal;
    return PassEligibility(
      eligible: blocked == null,
      reason: blocked ?? '',
      maxMinutes: 30,
    );
  }

  @override
  Future<PassLease> requestLease({
    required String planId,
    required Uint8List buddyProof,
    required int requestedMinutes,
    required String reason,
    String offlineTyped = '',
  }) async {
    final blocked = refusal;
    if (blocked != null) {
      throw PlatformException(code: blocked, message: blocked);
    }
    final lease = PassLease(
      grantId: 'lease-${_next++}',
      planId: planId,
      startsAtUnixMs: Int64(nowMs),
      endsAtUnixMs: Int64(nowMs + requestedMinutes * 60 * 1000),
      grantedMinutes: requestedMinutes,
      reason: reason,
    );
    requested.add((
      planId: planId,
      minutes: requestedMinutes,
      proved: buddyProof.isNotEmpty,
      offlineTyped: offlineTyped,
    ));
    leases.add(lease);
    return lease;
  }

  @override
  Future<List<PassLease>> activeLeases() async => leases;
}
