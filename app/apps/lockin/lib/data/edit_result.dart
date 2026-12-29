import 'package:flutter/services.dart';

/// Result of a change that can be refused or held for a grant.
class EditResult {
  const EditResult.ok()
    : ok = true,
      kind = null,
      reason = null,
      tunnelId = null,
      challengeId = null,
      challengeKind = null,
      sentence = null,
      entity = '',
      waitMinutes = 0,
      commandStatus = null;

  const EditResult.missingGrant(this.kind, {this.tunnelId})
    : ok = false,
      reason = null,
      challengeId = null,
      challengeKind = null,
      sentence = null,
      entity = '',
      waitMinutes = 0,
      commandStatus = null;

  const EditResult.refused(this.reason)
    : ok = false,
      kind = null,
      tunnelId = null,
      challengeId = null,
      challengeKind = null,
      sentence = null,
      entity = '',
      waitMinutes = 0,
      commandStatus = null;

  const EditResult.challenge(
    this.challengeId,
    this.challengeKind,
    this.sentence, {
    this.waitMinutes = 0,
    this.entity = '',
  }) : ok = false,
       kind = null,
       reason = null,
       tunnelId = null,
       commandStatus = null;

  /// A coordinator [NetworkCommandStatus] token.
  ///
  /// `applied` is the only token with [ok] set. Pending, accepted, and an
  /// empty host reply are not completions. Failed, cancelled, superseded,
  /// and blocked tokens keep the token as [reason].
  factory EditResult.command(String status) {
    final token = status.trim().isEmpty ? 'unspecified' : status.trim();
    final applied = token == 'applied';
    final quiet =
        applied ||
        token == 'pending' ||
        token == 'accepted' ||
        token == 'unspecified';
    return EditResult._command(
      ok: applied,
      commandStatus: token,
      reason: quiet ? null : token,
    );
  }

  const EditResult._command({
    required this.ok,
    required this.commandStatus,
    required this.reason,
  }) : kind = null,
       tunnelId = null,
       challengeId = null,
       challengeKind = null,
       sentence = null,
       entity = '',
       waitMinutes = 0;

  final bool ok;
  final String? kind;
  final String? reason;
  final String? tunnelId;
  final String? challengeId;
  final String? challengeKind;
  final String? sentence;
  final String entity;
  final int waitMinutes;

  /// Coordinator status token. Null when this result did not come from one.
  final String? commandStatus;

  /// Maps a host error. `MISSING_GRANT` in the code or message is [EditResult.missingGrant].
  factory EditResult.from(Object error) {
    final text = switch (error) {
      PlatformException(:final code, :final message) =>
        '$code ${message ?? ''}',
      _ => error.toString(),
    };
    if (error is PlatformException && error.code == 'EDIT_CHALLENGE') {
      return parseEditOutcome(error.message ?? '');
    }
    final grant = _grantKind(text);
    if (grant != null) {
      return EditResult.missingGrant(grant.kind, tunnelId: grant.tunnelId);
    }
    if (error is PlatformException) {
      final message = error.message?.trim();
      if (message != null && message.isNotEmpty) {
        return EditResult.refused(message);
      }
    }
    return EditResult.refused(text.trim());
  }
}

/// lockin-edit-outcome/1
///
/// A finished edit is empty text.
/// A challenge starts with the version line `v1`, then the challenge id, kind,
/// wait minutes, entity, and the sentence. The sentence may contain newlines.
/// Wait minutes are an unsigned decimal integer. A bad line is refused.
///
/// The same four fields without the version line are still accepted. Rust
/// `edit_challenge` and the upstream queue emit that form, and this pass cannot
/// change those producers. A version line other than `v1` is refused.
const editOutcomeVersion = 'v1';

/// Parses [editOutcomeVersion]. Empty text is a finished edit.
EditResult parseEditOutcome(String text) {
  if (text.trim().isEmpty) return const EditResult.ok();
  final lines = text.split('\n');
  final versioned = lines.first == editOutcomeVersion;
  if (!versioned && _foreignOutcomeVersion(lines.first)) {
    return EditResult.refused(text.trim());
  }
  final fields = versioned ? lines.sublist(1) : lines;
  if (fields.length < 4 || fields[0].isEmpty || !_waitMinutes(fields[2])) {
    return EditResult.refused(text.trim());
  }
  return EditResult.challenge(
    fields[0],
    fields[1],
    fields.skip(4).join('\n'),
    waitMinutes: int.parse(fields[2]),
    entity: fields[3],
  );
}

bool _foreignOutcomeVersion(String line) {
  if (!line.startsWith('v') || line.length < 2) return false;
  return int.tryParse(line.substring(1)) != null;
}

bool _waitMinutes(String line) => RegExp(r'^[0-9]+$').hasMatch(line);

class _ParsedGrant {
  const _ParsedGrant(this.kind, this.tunnelId);

  final String kind;
  final String? tunnelId;
}

_ParsedGrant? _grantKind(String text) {
  if (!text.contains('MISSING_GRANT')) return null;
  final named = RegExp(r'([A-Za-z0-9_]+):MISSING_GRANT(?::([A-Za-z0-9._-]+))?')
      .firstMatch(text);
  if (named == null) return const _ParsedGrant('MISSING_GRANT', null);
  final tunnel = named.group(2);
  return _ParsedGrant(
    named.group(1)!,
    tunnel == null || tunnel.isEmpty ? null : tunnel,
  );
}
