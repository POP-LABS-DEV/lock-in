import 'package:flutter/services.dart';
import 'package:lockin_proto/lockin_proto.dart';

/// Engine for requesting, querying, and revoking daytime general passes.
abstract class GeneralPassEngine {
  Future<PassLease> requestLease({
    String packageName = '',
    String domain = '',
    Uint8List? buddyProof,
    String typedFriction = '',
    required int requestedMinutes,
    required String reason,
  });

  Future<List<PassLease>> activeLeases();

  Future<void> revokeLease(String grantId);
}

/// Service managing daytime general pass exceptions for apps and websites.
class GeneralPassService {
  GeneralPassService(this._engine);

  final GeneralPassEngine _engine;

  /// Requests a daytime general pass for [packageName] or [domain].
  Future<PassLease> requestPass({
    String packageName = '',
    String domain = '',
    Uint8List? buddyProof,
    String typedFriction = '',
    required int minutes,
    required String reason,
  }) {
    if (packageName.trim().isEmpty && domain.trim().isEmpty) {
      throw ArgumentError('Either packageName or domain must be specified.');
    }
    if (minutes <= 0 || minutes > 60) {
      throw ArgumentError('Minutes must be between 1 and 60.');
    }
    return _engine.requestLease(
      packageName: packageName,
      domain: domain,
      buddyProof: buddyProof,
      typedFriction: typedFriction,
      requestedMinutes: minutes,
      reason: reason,
    );
  }

  /// Lists all active daytime pass leases.
  Future<List<PassLease>> activePasses() => _engine.activeLeases();

  /// Checks if a package or domain currently has an active daytime pass lease.
  Future<bool> hasActivePass({String? packageName, String? domain}) async {
    final leases = await activePasses();
    for (final lease in leases) {
      if (packageName != null &&
          packageName.isNotEmpty &&
          lease.planId == packageName) {
        return true;
      }
      if (domain != null && domain.isNotEmpty && lease.planId == domain) {
        return true;
      }
    }
    return false;
  }

  /// Revokes an active pass grant.
  Future<void> revokePass(String grantId) => _engine.revokeLease(grantId);
}

/// Stand-in in-memory pass engine for testing and local simulation.
