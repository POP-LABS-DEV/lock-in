import 'package:lockin_enforcer/lockin_enforcer.dart';
import 'package:lockin_proto/lockin_proto.dart';

import '../data/lockin_log.dart';
import '../relay/author_link.dart';
import '../relay/client.dart';

/// Resolves a posted limit via the author relay. Fail open on any error.
Future<void> lookupDrivingLimit({
  required double latitude,
  required double longitude,
  required double bearingDeg,
}) async {
  try {
    final link = await AuthorLink.open();
    if (link == null) return;
    final ticket = await link.ticket();
    if (ticket.isEmpty) {
      await link.close();
      return;
    }
    final RelayChannel channel;
    try {
      channel = authorChannel(link.authorAddress);
    } on StateError {
      await link.close();
      return;
    }
    try {
      final response = await AuthorServiceClient(channel).lookupSpeedLimit(
        LookupSpeedLimitRequest(
          latitude: latitude,
          longitude: longitude,
          bearingDeg: bearingDeg < 0 ? 0 : bearingDeg,
          authorTicket: ticket,
        ),
      );
      if (!response.known || response.limitKmh <= 0) return;
      await Enforcer().rememberDrivingLiveLimit(
        latitude,
        longitude,
        response.limitKmh,
      );
    } finally {
      await channel.shutdown();
      await link.close();
    }
  } catch (error) {
    LockinLog.event(
      operation: 'driving_limit_lookup',
      outcome: 'fail_open',
      reason: '$error',
    );
  }
}
