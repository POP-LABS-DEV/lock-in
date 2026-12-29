import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../data/enforcer_commitment_repo.dart';
import '../data/policy_repo.dart';
import '../data/providers.dart';
import 'buddy_provider.dart';
import 'session.dart';

/// Publishes [opened] as the live buddy session and wires its [DeviceLink]
/// into the enforcer repos used for CRDT sync.
void wireLiveBuddySession(WidgetRef ref, BuddySession opened) {
  opened.startWatching();
  ref.read(liveBuddySessionProvider.notifier).state = opened;
  final policyRepo = ref.read(policyRepoProvider);
  if (policyRepo is EnforcerPolicyRepo) {
    policyRepo.deviceLink = opened.deviceLink;
  }
  final commitRepo = ref.read(commitmentRepoProvider);
  if (commitRepo is EnforcerCommitmentRepo) {
    commitRepo.deviceLink = opened.deviceLink;
  }
}
