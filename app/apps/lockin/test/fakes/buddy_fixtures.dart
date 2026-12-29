import 'package:lockin_proto/lockin_proto.dart';

const heldInstallApp = 'com.example.held';

Partnership testBuddyPartnership({String id = 'alex', String name = 'Alex'}) {
  return Partnership(
    id: id,
    partnerDisplayName: name,
    status: PartnershipStatus.PARTNERSHIP_STATUS_ACTIVE,
    sharing: SharingPolicy(grantRequests: true),
  );
}
