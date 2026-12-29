import 'package:flutter/material.dart' hide Flow;
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

import '../rule_save.dart';

int _newRuleSeq = 0;

String mintRuleId() => 'rule-${++_newRuleSeq}';

String _targetKind(RuleTarget target) =>
    target.kind.isEmpty ? 'app' : target.kind;

String _targetExtensionId(RuleTarget target) => canonicalExtensionId(
  target.extensionId,
  _targetKind(target),
  target.package.isEmpty ? target.name : target.package,
);

String canonicalExtensionId(String extensionId, String kind, String key) {
  if (extensionId.isNotEmpty && extensionId != appsExtensionId) {
    return extensionId;
  }
  return switch (kind) {
    'host' || 'surface' => webExtensionId,
    'list' => 'lock-in.extension.list.$key',
    'category' => detectExtensionId,
    'app_list' => appsExtensionId,
    _ => _extensionIdForKind(kind),
  };
}

String _stripScheme(String raw) {
  final trimmed = raw.trim();
  if (trimmed.startsWith('https://')) return trimmed.substring(8);
  if (trimmed.startsWith('http://')) return trimmed.substring(7);
  return trimmed;
}

/// Converts a [RuleTarget] to a [SelectorRef], splitting `host/path` for `host` targets.
SelectorRef selectorFromTarget(RuleTarget target, {SelectorRef? base}) {
  final kind = _targetKind(target);
  var rawKey = target.package.isEmpty ? target.name : target.package;
  final extId = canonicalExtensionId(target.extensionId, kind, rawKey);
  final params = <MapEntry<String, String>>[
    if (base != null)
      for (final entry in base.params.entries)
        if (kind != 'host' || entry.key != 'path') entry,
  ];
  if (kind == 'host') {
    rawKey = _stripScheme(rawKey);
    final slash = rawKey.indexOf('/');
    if (slash > 0) {
      final host = rawKey.substring(0, slash);
      final path = rawKey.substring(slash);
      rawKey = host;
      params.add(MapEntry('path', path));
    }
  }
  return SelectorRef(
    extensionId: extId,
    kind: kind,
    key: rawKey,
    params: params,
    label: target.name,
  );
}

/// Reconstructs `host/path` from a `host` [SelectorRef] when `params['path']` is set.
String hostTargetKey(SelectorRef select) {
  if (select.kind == 'host') {
    final path = select.params['path'] ?? '';
    if (path.isNotEmpty && !select.key.contains('/')) {
      final normalized = path.startsWith('/') ? path : '/$path';
      return '${select.key}$normalized';
    }
  }
  return select.key;
}

bool isHostException(SelectorRef ref) =>
    ref.kind == 'host' &&
    (ref.extensionId.isEmpty || ref.extensionId == webExtensionId);

const everythingExceptParam = 'installed_apps_except';

bool isEverythingException(SelectorRef ref) =>
    ref.kind == 'app' && (ref.params[everythingExceptParam] ?? '') == '1';

SelectorRef everythingException(RuleTarget target) {
  final key = target.package.isEmpty ? target.name : target.package;
  return SelectorRef(
    extensionId: appsExtensionId,
    kind: 'app',
    key: key,
    label: target.name.isEmpty ? key : target.name,
    params: [MapEntry(everythingExceptParam, '1')],
  );
}

void writeEverythingScope(Flow flow, RuleDraft draft) {
  flow.exceptions.removeWhere(isEverythingException);
  if (!draft.everythingMode) {
    if (flow.hasUniverse() &&
        flow.universe.domain == UniverseDomain.UNIVERSE_DOMAIN_INSTALLED_APPS) {
      flow.selectMode = SelectMode.SELECT_MODE_LISTED;
      flow.clearUniverse();
    }
    return;
  }
  flow.selectMode = SelectMode.SELECT_MODE_ALL_EXCEPT_LISTED;
  flow.universe = TargetUniverse(
    domain: UniverseDomain.UNIVERSE_DOMAIN_INSTALLED_APPS,
  );
  for (final ex in draft.appExclusions) {
    final selector = everythingException(ex);
    if (selector.key.isEmpty) continue;
    if (flow.exceptions.any(
      (existing) =>
          existing.kind == selector.kind && existing.key == selector.key,
    )) {
      continue;
    }
    flow.exceptions.add(selector);
  }
}

bool isSocialException(SelectorRef ref) =>
    ref.extensionId.startsWith('lock-in.extension.social.') &&
    (ref.kind == 'surface' || socialEntityKinds.contains(ref.kind));

List<RuleTarget> uniqueRuleTargets(Iterable<RuleTarget> targets) {
  final seen = <(String, String, String)>{};
  return [
    for (final target in targets)
      if (seen.add((
        _targetExtensionId(target),
        _targetKind(target),
        target.package.isEmpty ? target.name : target.package,
      )))
        target,
  ];
}

String _extensionIdForKind(String kind) {
  return switch (kind) {
    'list' => webExtensionId,
    'category' => detectExtensionId,
    'host' => webExtensionId,
    'app_list' => appsExtensionId,
    _ => appsExtensionId,
  };
}

IconData iconForPackage(String package) => PopularTargets.iconFor(package);
