import 'package:lockin_proto/lockin_proto.dart';

/// Shown after a night pass is granted. The device lock is still held.
const nightPassOpen = 'Night pass is on. The device lock stays.';

/// What the offline typed-text path asks for on the night stack.
const nightOfflinePhrase = 'I still want this open.';

const nightPlanId = 'sleep';

Partnership nightPartnership() {
  return Partnership(
    id: '',
    status: PartnershipStatus.PARTNERSHIP_STATUS_UNSPECIFIED,
    sharing: SharingPolicy(grantRequests: true),
  );
}

BarrierStack nightBarrierStack() {
  return BarrierStack(
    offlineAfterMinutes: 15,
    paths: [
      UnlockPath(
        id: 'buddy',
        buddy: BuddyPath(partnershipIds: [], minApprovals: 1),
      ),
    ],
    offline: BarrierStack(
      paths: [
        UnlockPath(id: 'offline-wait', wait: WaitPath(minutes: 60)),
        UnlockPath(
          id: 'offline-type',
          typedText: TypedTextPath(custom: nightOfflinePhrase),
        ),
      ],
    ),
  );
}

/// Buddy path on [path], including a window-wrapped buddy. Matches Rust
/// `buddy_of`.
BuddyPath? buddyOf(UnlockPath path) {
  if (path.hasBuddy()) return path.buddy;
  if (path.hasWindow() && path.window.hasBuddy()) return path.window.buddy;
  return null;
}

/// Approvals required for buddy mint. Matches Rust `buddy_needed`: max across
/// buddy paths, `minApprovals <= 0` → 1, no buddy path → 1.
int neededApprovals(BarrierStack stack) {
  var needed = 0;
  for (final path in stack.paths) {
    final buddy = buddyOf(path);
    if (buddy == null) continue;
    final min = buddy.minApprovals;
    final n = min <= 0 ? 1 : min;
    if (n > needed) needed = n;
  }
  return needed <= 0 ? 1 : needed;
}

/// Named partnership ids on the first buddy path. Empty means any linked partner.
List<String> namedPartnerIds(BarrierStack stack) {
  for (final path in stack.paths) {
    final buddy = buddyOf(path);
    if (buddy != null) return List<String>.from(buddy.partnershipIds);
  }
  return const [];
}

int? waitMinutes(BarrierStack stack) {
  for (final path in stack.paths) {
    if (path.whichKind() == UnlockPath_Kind.wait) return path.wait.minutes;
  }
  return null;
}

String offlinePhraseOf(BarrierStack stack) {
  if (!stack.hasOffline()) return '';
  for (final path in stack.offline.paths) {
    if (path.whichKind() == UnlockPath_Kind.typedText) {
      return path.typedText.custom;
    }
  }
  return '';
}

/// Empty when the offline stack is a wait plus one typed line.
String? offlineShapeFault(BarrierStack stack) {
  if (!stack.hasOffline()) return 'offline path is not open';
  final kinds = stack.offline.paths.map((path) => path.whichKind()).toList();
  final wait = kinds.where((kind) => kind == UnlockPath_Kind.wait).length;
  final typed = kinds.where((kind) => kind == UnlockPath_Kind.typedText).length;
  if (wait != 1 || typed != 1 || kinds.length != 2) {
    return 'offline path must be a wait and typed text';
  }
  if (offlinePhraseOf(stack).isEmpty) return 'offline path has no typed text';
  return null;
}
