import 'dart:async';

import 'package:flutter/services.dart';
import 'package:lockin_enforcer/lockin_enforcer.dart';
import 'package:lockin_proto/lockin_proto.dart';

import '../relay/devices.dart';
import 'edit_result.dart';
import 'lockin_log.dart';

abstract class PolicyRepo {
  Future<Uint8List> readBundle();

  /// Encoded `PendingEdits`. Empty when nothing is queued.
  Future<Uint8List> readPendingEdits();

  /// Replaces the stored bundle on disk with [bundle].
  Future<EditResult> restoreBundle(Uint8List bundle);

  Future<EditResult> applyFlow(Uint8List flow, {bool remove = false});

  /// SimulationResult bytes for a SimulationRequest. Does not write the store.
  Future<Uint8List> previewNow(Uint8List bundle, Uint8List request);

  Future<EditResult> completeEdit({
    required String editId,
    required String passphrase,
    required String sentence,
    required Uint8List grant,
    required bool buddyLinked,
    required int nowUnixMs,
    required String trustedSecret,
    required String typed,
    required int utcOffsetMinutes,
    required String routeId,
  });

  Future<EditResult> cancelEdit(String editId);

  Future<EditResult> completeEditNfc(
    String editId,
    Uint8List payload,
    int nowUnixMs,
  );

  Future<EditResult> completeEditQr(
    String editId,
    String payload,
    int nowUnixMs,
  );

  Future<EditResult> applyNight(Uint8List plan);

  Future<EditResult> applyAlarms(Uint8List plans);

  /// Alarm plans from `policy_alarms.pb`. Empty bytes are an empty list.
  Future<Uint8List> readAlarms();

  /// Marks one alarm disarmed after its unlock barrier passes and returns the
  /// minutes still to wait. 0 means it is disarmed. A refusal throws.
  Future<int> disableAlarm(String planId, AlarmUnlockProof proof);

  /// The user's sounds, by uuid. The copy lives in the app's private store.
  Future<List<AlarmSoundOption>> listAlarmSounds();

  /// Copies a picked file into the private store and returns its uuid.
  Future<String> addAlarmSound(
    Uint8List bytes, {
    required String ext,
    required String name,
  });

  /// Drops a stored copy. Alarms using it fall back to the default tone.
  Future<void> removeAlarmSound(String uuid);

  Future<EditResult> applyProfile(Uint8List profile, {bool remove = false});

  Future<EditResult> applySettings(Uint8List settings);

  Future<EditResult> applyWebConfig(Uint8List config);

  /// Downloads subscribed site lists and FMHY. The call returns before the files land.
  Future<void> requestSiteListSync();

  /// `freeze_installs` on the active commitment level.
  ///
  /// [grant] is an encoded Grant. The live enforcer needs one to turn the hold off.
  Future<EditResult> applyHoldInstalls(bool hold, {Uint8List? grant});

  Future<EditResult> applyProtectAppOverwrite(bool protect);

  /// `block_browser_vpn_extensions` on the active commitment level.
  Future<EditResult> applyBlockBrowserVpnExtensions(bool block);

  /// Encoded ActivityLog beside the policy bundle.
  Future<Uint8List> readActivity();

  Future<void> recordGrant(Uint8List grant);

  Future<void> noteBlockAnswer(String id, String why);

  Future<void> writeReflection(String text);

  /// Copies a catalog manifest into installed-extensions.pb.
  Future<EditResult> installExtension(Uint8List manifest, Uint8List config);

  /// Drops a user pack. Builtins are refused.
  Future<EditResult> removeExtension(String extensionId);

  /// Queues unlinking the buddy while the lock is on.
  Future<EditResult> beginBuddyUnlink(int nowUnixMs);

  /// Queues turning buddy browsing sharing off while the lock is on.
  Future<EditResult> beginBuddyBrowsingOff(int nowUnixMs);

  Future<Uint8List> readAppProfiles();

  Future<EditResult> saveAppList(Uint8List listBytes, int nowUnixMs);

  Future<EditResult> deleteAppList(String listId, int nowUnixMs);

  Future<EditResult> saveStrikePolicy(Uint8List policyBytes, int nowUnixMs);

  /// Leaves an app open, or takes a user add or a curated default off that list.
  Future<EditResult> commitOpenApp({
    required String packageId,
    required String label,
    required bool include,
    required bool defaultApp,
    required int nowUnixMs,
  });

  /// Adds and/or removes user-approved domain overrides on `NetworkPolicy.allowed_hosts`.
  /// Adding entries is gated by Device Protection; removing applies immediately.
  Future<EditResult> commitAllowedHosts({
    required Uint8List addHosts,
    required Uint8List removeHosts,
    required int nowUnixMs,
  });

  /// Saves or clears the dedicated Device Owner protection layer from an encoded
  /// ProtectionUnlockPlan. Only editable while general protection is off.
  Future<EditResult> saveDecommissionProtectionPlan(
    Uint8List plan, {
    bool clear = false,
    required int nowUnixMs,
  });

  /// Schedules or updates an auto-rearm timer for a toggled-off item.
  Future<EditResult> scheduleRearm({
    required String entity,
    required String entityId,
    String field = '',
    required int rearmAtUnixMs,
    String label = '',
  });

  /// Cancels a scheduled auto-rearm timer by id or entityId.
  Future<EditResult> cancelRearm(String id);

  /// Applies any due auto-rearm timers right now.
  Future<EditResult> applyDueRearms(int nowUnixMs);
}

class EnforcerPolicyRepo implements PolicyRepo {
  EnforcerPolicyRepo(this._enforcer, {this.deviceLink});

  final Enforcer _enforcer;
  DeviceLink? deviceLink;

  @override
  Future<Uint8List> readBundle() async {
    final bundle = await _enforcer.readBundle();
    return bundle.writeToBuffer();
  }

  @override
  Future<Uint8List> readPendingEdits() => _enforcer.readPendingEdits();

  @override
  Future<EditResult> restoreBundle(Uint8List bundle) async {
    final incoming = PolicyBundle.fromBuffer(bundle);
    final current = PolicyBundle.fromBuffer(await readBundle());
    if (_restoreDisarmsProtection(current, incoming)) {
      return const EditResult.refused(
        'Cannot restore a backup that would weaken active protection.',
      );
    }
    return _edit(() => _enforcer.writeBundle(incoming));
  }

  @override
  Future<EditResult> applyFlow(Uint8List flow, {bool remove = false}) {
    final operation = remove ? 'rule_remove_flow' : 'rule_save_flow';
    return _measureEdit(
      operation,
      () => _edit(
        () => _enforcer.applyFlow(Flow.fromBuffer(flow), remove: remove),
      ),
    );
  }

  @override
  Future<Uint8List> previewNow(Uint8List bundle, Uint8List request) {
    return _enforcer.previewNow(bundle, request);
  }

  @override
  Future<EditResult> completeEdit({
    required String editId,
    required String passphrase,
    required String sentence,
    required Uint8List grant,
    required bool buddyLinked,
    required int nowUnixMs,
    required String trustedSecret,
    required String typed,
    required int utcOffsetMinutes,
    required String routeId,
  }) async {
    try {
      return _syncedOutcome(
        await _enforcer.completeEdit(
          editId: editId,
          passphrase: passphrase,
          sentence: sentence,
          grant: grant,
          buddyLinked: buddyLinked,
          nowUnixMs: nowUnixMs,
          trustedSecret: trustedSecret,
          typed: typed,
          utcOffsetMinutes: utcOffsetMinutes,
          routeId: routeId,
        ),
      );
    } catch (error) {
      return EditResult.from(error);
    }
  }

  @override
  Future<EditResult> cancelEdit(String editId) async {
    try {
      return parseEditOutcome(await _enforcer.cancelEdit(editId));
    } catch (error) {
      return EditResult.from(error);
    }
  }

  @override
  Future<EditResult> completeEditNfc(
    String editId,
    Uint8List payload,
    int nowUnixMs,
  ) async {
    try {
      return _syncedOutcome(
        await _enforcer.completeEditNfc(editId, payload, nowUnixMs),
      );
    } catch (error) {
      return EditResult.from(error);
    }
  }

  @override
  Future<EditResult> completeEditQr(
    String editId,
    String payload,
    int nowUnixMs,
  ) async {
    try {
      return _syncedOutcome(
        await _enforcer.completeEditQr(editId, payload, nowUnixMs),
      );
    } catch (error) {
      return EditResult.from(error);
    }
  }

  @override
  Future<EditResult> beginBuddyUnlink(int nowUnixMs) =>
      _beginEditOutcome(() => _enforcer.beginBuddyUnlink(nowUnixMs));

  @override
  Future<EditResult> beginBuddyBrowsingOff(int nowUnixMs) =>
      _beginEditOutcome(() => _enforcer.beginBuddyBrowsingOff(nowUnixMs));

  @override
  Future<Uint8List> readAppProfiles() => _enforcer.readAppProfiles();

  @override
  Future<EditResult> saveAppList(Uint8List listBytes, int nowUnixMs) {
    return _edit(
      () => _enforcer.saveAppList(
        AppListDefinition.fromBuffer(listBytes),
        nowUnixMs,
      ),
    );
  }

  @override
  Future<EditResult> deleteAppList(String listId, int nowUnixMs) {
    return _edit(() => _enforcer.deleteAppList(listId, nowUnixMs));
  }

  @override
  Future<EditResult> saveStrikePolicy(Uint8List policyBytes, int nowUnixMs) {
    return _edit(
      () => _enforcer.saveStrikePolicy(
        PackageStrikePolicy.fromBuffer(policyBytes),
        nowUnixMs,
      ),
    );
  }

  Future<EditResult> _beginEditOutcome(
    Future<String> Function() attempt,
  ) async {
    try {
      return parseEditOutcome(await attempt());
    } catch (error) {
      final first = EditResult.from(error);
      if ((first.reason ?? '').contains('edit_pending')) {
        try {
          await _enforcer.cancelEdit('');
          return parseEditOutcome(await attempt());
        } catch (retryError) {
          return EditResult.from(retryError);
        }
      }
      return first;
    }
  }

  @override
  Future<EditResult> commitOpenApp({
    required String packageId,
    required String label,
    required bool include,
    required bool defaultApp,
    required int nowUnixMs,
  }) async {
    Future<EditResult> attempt() async => _syncedOutcome(
      await _enforcer.commitOpenApp(
        packageId: packageId,
        label: label,
        include: include,
        defaultApp: defaultApp,
        nowUnixMs: nowUnixMs,
      ),
    );
    try {
      return await attempt();
    } catch (error) {
      final first = EditResult.from(error);
      if ((first.reason ?? '').contains('edit_pending')) {
        try {
          await _enforcer.cancelEdit('');
          return await attempt();
        } catch (retryError) {
          return EditResult.from(retryError);
        }
      }
      return first;
    }
  }

  @override
  Future<EditResult> commitAllowedHosts({
    required Uint8List addHosts,
    required Uint8List removeHosts,
    required int nowUnixMs,
  }) async {
    Future<EditResult> attempt() async => _syncedOutcome(
      await _enforcer.commitAllowedHosts(
        addHosts: addHosts,
        removeHosts: removeHosts,
        nowUnixMs: nowUnixMs,
      ),
    );
    try {
      return await attempt();
    } catch (error) {
      final first = EditResult.from(error);
      if ((first.reason ?? '').contains('edit_pending')) {
        try {
          await _enforcer.cancelEdit('');
          return await attempt();
        } catch (retryError) {
          return EditResult.from(retryError);
        }
      }
      return first;
    }
  }

  @override
  Future<EditResult> applyNight(Uint8List plan) {
    return _measureEdit(
      'night_plan_apply',
      () => _edit(() => _enforcer.applyNight(NightPlan.fromBuffer(plan))),
    );
  }

  @override
  Future<EditResult> applyAlarms(Uint8List plans) {
    return _measureEdit(
      'alarm_plans_apply',
      () => _edit(() => _enforcer.applyAlarms(AlarmPlans.fromBuffer(plans))),
    );
  }

  @override
  Future<Uint8List> readAlarms() async {
    final plans = await _enforcer.readAlarms();
    return plans.writeToBuffer();
  }

  @override
  Future<int> disableAlarm(String planId, AlarmUnlockProof proof) {
    return _enforcer.disableAlarm(planId, proof);
  }

  @override
  Future<List<AlarmSoundOption>> listAlarmSounds() =>
      _enforcer.listAlarmSounds();

  @override
  Future<String> addAlarmSound(
    Uint8List bytes, {
    required String ext,
    required String name,
  }) {
    return _enforcer.addAlarmSound(bytes, ext: ext, name: name);
  }

  @override
  Future<void> removeAlarmSound(String uuid) =>
      _enforcer.removeAlarmSound(uuid);

  @override
  Future<EditResult> applyProfile(
    Uint8List profile, {
    bool remove = false,
  }) async {
    final operation = remove ? 'profile_remove' : 'profile_save';
    return _measureEdit(operation, () async {
      final result = await _edit(
        () =>
            _enforcer.applyProfile(Profile.fromBuffer(profile), remove: remove),
      );
      final reason = result.reason ?? '';
      if (reason.contains('profile_has_rules')) {
        return const EditResult.refused(
          'Rules still belong to it. Move them to another profile first.',
        );
      }
      if (reason.contains('empty_id')) {
        return const EditResult.refused('It has no id.');
      }
      return result;
    });
  }

  @override
  Future<EditResult> applySettings(Uint8List settings) {
    return _measureEdit(
      'settings_apply',
      () => _edit(
        () => _enforcer.applySettings(LockinSettings.fromBuffer(settings)),
      ),
    );
  }

  @override
  Future<EditResult> applyWebConfig(Uint8List config) {
    return _measureEdit(
      'web_config_apply',
      () => _edit(() => _enforcer.applyWebConfig(WebConfig.fromBuffer(config))),
    );
  }

  @override
  Future<void> requestSiteListSync() => _enforcer.requestSiteListSync();

  @override
  Future<EditResult> applyHoldInstalls(bool hold, {Uint8List? grant}) {
    return _measureEdit(
      hold ? 'install_hold_enable' : 'install_hold_disable',
      () => _edit(
        () => _enforcer.applyHoldInstalls(
          hold,
          grant ?? Uint8List(0),
          DateTime.now().millisecondsSinceEpoch,
        ),
      ),
    );
  }

  @override
  Future<EditResult> applyProtectAppOverwrite(bool protect) {
    return _measureEdit(
      protect
          ? 'app_overwrite_protect_enable'
          : 'app_overwrite_protect_disable',
      () => _edit(
        () => _enforcer.applyProtectAppOverwrite(
          protect,
          DateTime.now().millisecondsSinceEpoch,
        ),
      ),
    );
  }

  @override
  Future<EditResult> applyBlockBrowserVpnExtensions(bool block) {
    return _measureEdit(
      block ? 'browser_vpn_block_enable' : 'browser_vpn_block_disable',
      () => _edit(
        () => _enforcer.applyBlockBrowserVpnExtensions(
          block,
          DateTime.now().millisecondsSinceEpoch,
        ),
      ),
    );
  }

  @override
  Future<Uint8List> readActivity() async {
    final log = await _enforcer.readActivity();
    return log.writeToBuffer();
  }

  @override
  Future<void> recordGrant(Uint8List grant) {
    return _enforcer.recordGrant(Grant.fromBuffer(grant));
  }

  @override
  Future<void> noteBlockAnswer(String id, String why) {
    return _enforcer.noteBlockAnswer(id, why);
  }

  @override
  Future<void> writeReflection(String text) {
    return _enforcer.writeReflection(text);
  }

  @override
  Future<EditResult> installExtension(Uint8List manifest, Uint8List config) {
    return _edit(() => _enforcer.installExtension(manifest, config));
  }

  @override
  Future<EditResult> removeExtension(String extensionId) {
    return _edit(() => _enforcer.removeExtension(extensionId));
  }

  @override
  Future<EditResult> saveDecommissionProtectionPlan(
    Uint8List plan, {
    bool clear = false,
    required int nowUnixMs,
  }) => _edit(
    () => _enforcer.saveDecommissionProtectionPlan(
      plan,
      clear: clear,
      nowUnixMs: nowUnixMs,
    ),
  );

  @override
  Future<EditResult> scheduleRearm({
    required String entity,
    required String entityId,
    String field = '',
    required int rearmAtUnixMs,
    String label = '',
  }) {
    return _edit(
      () => _enforcer.scheduleRearm(
        entity: entity,
        entityId: entityId,
        field: field,
        rearmAtUnixMs: rearmAtUnixMs,
        label: label,
      ),
    );
  }

  @override
  Future<EditResult> cancelRearm(String id) {
    return _edit(() => _enforcer.cancelRearm(id));
  }

  @override
  Future<EditResult> applyDueRearms(int nowUnixMs) {
    return _edit(() => _enforcer.applyDueRearms(nowUnixMs));
  }

  Future<EditResult> _edit(Future<Object?> Function() call) async {
    try {
      deviceLink?.noteLocalEdit();
      await call();
      deviceLink?.noteLocalEdit();
      unawaited(_syncPolicy());
      return const EditResult.ok();
    } catch (error) {
      final first = EditResult.from(error);
      if ((first.reason ?? '').contains('edit_pending')) {
        try {
          await _enforcer.cancelEdit('');
          deviceLink?.noteLocalEdit();
          await call();
          deviceLink?.noteLocalEdit();
          unawaited(_syncPolicy());
          return const EditResult.ok();
        } catch (retryError) {
          return EditResult.from(retryError);
        }
      }
      return first;
    }
  }

  Future<EditResult> _measureEdit(
    String operation,
    Future<EditResult> Function() call,
  ) async {
    final result = await LockinLog.measure(
      operation,
      call,
      isSuccess: (editResult) => editResult.ok,
    );
    if (!result.ok) {
      LockinLog.event(
        operation: operation,
        outcome: result.challengeId != null
            ? 'challenge'
            : result.kind != null
            ? 'missing_grant'
            : 'refused',
      );
    }
    return result;
  }

  /// Parses an edit outcome and pushes the new bundle once it took effect.
  EditResult _syncedOutcome(String raw) {
    final result = parseEditOutcome(raw);
    if (result.ok) {
      deviceLink?.noteLocalEdit();
      unawaited(_syncPolicy());
    }
    return result;
  }

  Future<void> _syncPolicy() async {
    if (isDesktopHost) {
      // The daemon owns the sync engine on the computer; nudge it to push now.
      try {
        await DesktopDaemonClient.instance.triggerSync();
      } catch (_) {
        // The daemon retries on its own schedule.
      }
      return;
    }
    final link = deviceLink;
    if (link == null) return;
    try {
      await link.syncPolicyBundleGuarded(
        readLocal: _enforcer.readBundle,
        writeLocal: _enforcer.writeBundle,
      );
    } catch (_) {
      // Non-blocking background sync failures do not fail the local edit.
    }
  }
}

bool _restoreDisarmsProtection(PolicyBundle current, PolicyBundle incoming) {
  if (!_protectionActive(current.commitment)) return false;
  if (_commitmentRank(incoming.commitment) <
      _commitmentRank(current.commitment)) {
    return true;
  }
  return current.flows.any(
    (flow) =>
        flow.enabled &&
        !incoming.flows.any((kept) => kept.id == flow.id && kept.enabled),
  );
}

bool _protectionActive(Commitment? commitment) {
  if (commitment == null) return false;
  return commitment.levels.any(
    (level) =>
        level.id.isNotEmpty &&
        level.id == commitment.activeLevelId &&
        level.rank > 0,
  );
}

int _commitmentRank(Commitment? commitment) {
  if (commitment == null) return 0;
  for (final level in commitment.levels) {
    if (level.id.isNotEmpty && level.id == commitment.activeLevelId) {
      return level.rank;
    }
  }
  return 0;
}
