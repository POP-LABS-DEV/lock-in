import 'dart:async';
import 'dart:typed_data';

import 'package:fixnum/fixnum.dart';
import 'package:flutter/material.dart' hide Flow;
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

import '../data/edit_result.dart';
import '../data/providers.dart';
import '../enforcer_provider.dart';
import 'active_blocks_view.dart';
import 'cross_device_apps.dart';
import 'decode.dart';
import 'edit_outcome.dart';
import 'present.dart';
import 'site_favicon_cache.dart';

/// The blocks list opened from the Rules home card.
///
/// Dismiss writes the selected releases. Device Protection queues one loosen
/// challenge for that selection and does not release anything until it passes.
class ActiveBlocksPage extends ConsumerStatefulWidget {
  const ActiveBlocksPage({super.key});

  @override
  ConsumerState<ActiveBlocksPage> createState() => _ActiveBlocksPageState();
}

class _ActiveBlocksPageState extends ConsumerState<ActiveBlocksPage> {
  List<ActiveBlockGroupView> _groups = const [];
  List<DismissedBlock> _dismissed = const [];
  List<ActiveQuotaRow> _quotas = const [];
  List<UpcomingBlockRow> _upcoming = const [];
  String? _notice;
  var _loading = true;

  @override
  void initState() {
    super.initState();
    unawaited(_load());
  }

  Future<void> _load() async {
    try {
      final enforcer = ref.read(enforcerProvider);
      final now = DateTime.now().millisecondsSinceEpoch;
      final bytes = await enforcer.activeBlocks();
      final grants = await enforcer.blockReleaseGrants(now);
      if (!mounted) return;
      final faces = bytes.isEmpty && grants.isEmpty
          ? (
              icons: const <String, Uint8List>{},
              labels: const <String, String>{},
            )
          : await loadAppFaces(ref);
      final flowData = await _flowsById();
      final titles = {
        for (final flow in flowData.values) flow.id: flowDisplayTitle(flow),
      };
      if (!mounted) return;
      final decoded = bytes.isEmpty ? null : ActiveBlocks.fromBuffer(bytes);
      void applyIcons(Map<String, Uint8List> merged, Set<String> nsfw) {
        if (!mounted) return;
        setState(() {
          _groups = decoded == null
              ? const []
              : activeBlockGroups(
                  decoded,
                  faces.labels,
                  icons: merged,
                  nsfwHosts: nsfw,
                  flowTitles: titles,
                );
          _quotas = decoded == null
              ? const []
              : activeQuotaRows(
                  decoded,
                  faces.labels,
                  now,
                  icons: merged,
                  nsfwHosts: nsfw,
                  flowTitles: titles,
                  flows: flowData,
                );
          _upcoming = decoded == null
              ? const []
              : upcomingBlockRows(
                  decoded,
                  faces.labels,
                  now,
                  icons: merged,
                  nsfwHosts: nsfw,
                  flowTitles: titles,
                  flows: flowData,
                );
          _dismissed = dismissedBlocks(
            grants,
            faces.labels,
            titles,
            icons: merged,
            nsfwHosts: nsfw,
          );
          _loading = false;
        });
      }

      applyIcons(faces.icons, const {});
      final hostKeys = collectActiveWebsiteHosts(decoded, grants);
      if (hostKeys.isNotEmpty) {
        final resolved = await loadSafeWebsiteIcons(
          ref,
          hostKeys,
          appIcons: faces.icons,
        );
        if (!mounted) return;
        if (resolved.icons.isNotEmpty || resolved.nsfwHosts.isNotEmpty) {
          applyIcons({...faces.icons, ...resolved.icons}, resolved.nsfwHosts);
        }
      }
    } catch (_) {
      if (!mounted) return;
      setState(() {
        _groups = const [];
        _dismissed = const [];
        _quotas = const [];
        _upcoming = const [];
        _notice = 'Blocks were not loaded.';
        _loading = false;
      });
    }
  }

  Future<Map<String, Flow>> _flowsById() async {
    try {
      final bundle = decodeBundle(
        await ref.read(policyRepoProvider).readBundle(),
      );
      return {
        for (final flow in bundle.flows)
          if (flow.id.isNotEmpty) flow.id: flow,
      };
    } catch (_) {
      return const {};
    }
  }

  Future<void> _dismiss(List<ActiveBlockEntry> selected) async {
    if (selected.isEmpty) return;
    final now = DateTime.now();
    final batch = BlockReleaseBatch(
      releases: [
        for (final entry in selected)
          BlockRelease(
            flowId: entry.flowId,
            targetKey: entry.targetKey,
            untilUnixMs: Int64(entry.untilUnixMs),
            label: entry.title,
          ),
      ],
    );
    EditResult result;
    final enforcer = ref.read(enforcerProvider);
    Future<EditResult> submit() async {
      try {
        final raw = await enforcer.commitBlockReleases(
          batch: batch.writeToBuffer(),
          nowUnixMs: now.millisecondsSinceEpoch,
          utcOffsetMinutes: now.timeZoneOffset.inMinutes,
        );
        return parseEditOutcome(raw);
      } catch (error) {
        return EditResult.from(error);
      }
    }

    result = await submit();
    if ((result.reason ?? '').contains('edit_pending')) {
      try {
        await enforcer.cancelEdit('');
        result = await submit();
      } catch (_) {}
    }
    if (!mounted) return;
    final refused = refusalLine(result, 'Dismiss');
    if (refused != null) {
      setState(() => _notice = refused);
      return;
    }
    if (result.challengeId != null && result.challengeId!.isNotEmpty) {
      final passed = await openHeldEdit(context, result);
      if (!mounted || !passed) return;
    }
    await _load();
    if (!mounted) return;
    if (_groups.isEmpty &&
        _dismissed.isEmpty &&
        _quotas.isEmpty &&
        _upcoming.isEmpty) {
      context.pop();
    }
  }

  Future<void> _restore(DismissedBlock block) async {
    try {
      await ref.read(enforcerProvider).revokeBlockReleases([
        block.grantId,
      ], DateTime.now().millisecondsSinceEpoch);
    } catch (_) {
      if (!mounted) return;
      setState(() => _notice = 'That block was not turned back on.');
      return;
    }
    await _load();
    if (!mounted) return;
    if (_groups.isEmpty &&
        _dismissed.isEmpty &&
        _quotas.isEmpty &&
        _upcoming.isEmpty) {
      context.pop();
    }
  }

  Future<void> _openFlow(String flowId) async {
    if (flowId.isEmpty) return;
    await context.push('/edit?id=$flowId');
    if (mounted) await _load();
  }

  Future<void> _openUpcoming(UpcomingBlockRow row) async {
    if (row.isNight) {
      await context.push('/rules/night');
    } else if (row.flowId.isNotEmpty) {
      await context.push('/edit?id=${row.flowId}');
    }
    if (mounted) await _load();
  }

  @override
  Widget build(BuildContext context) {
    if (_loading) {
      return LockinScaffold(
        title: 'Blocked',
        onBack: () => context.pop(),
        body: const LockinBusy(label: 'Loading blocks.'),
      );
    }
    return ActiveBlocksScreen(
      groups: _groups,
      dismissed: _dismissed,
      quotas: _quotas,
      upcoming: _upcoming,
      notice: _notice,
      onBack: () => context.pop(),
      onDismiss: (selected) => unawaited(_dismiss(selected)),
      onRestore: (block) => unawaited(_restore(block)),
      onOpenRule: (flowId) => unawaited(_openFlow(flowId)),
      onOpenUpcoming: (row) => unawaited(_openUpcoming(row)),
    );
  }
}
