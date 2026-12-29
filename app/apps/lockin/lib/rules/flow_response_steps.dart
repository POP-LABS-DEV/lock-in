import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

List<ResponseStep> responseSteps(RuleDraft draft) {
  const firstAttempt = 1;
  final later = _phoneAction(draft.laterAction.trim());
  final laterFrom = draft.laterAfter < firstAttempt + 1
      ? firstAttempt + 1
      : draft.laterAfter;
  return [
    if (draft.pause && draft.pauseSeconds > 0)
      ResponseStep(
        fromAttempt: firstAttempt,
        delay: DelayAction(seconds: draft.pauseSeconds),
      ),
    _actionStep(draft, fromAttempt: firstAttempt, action: draft.action),
    if (later != null && later != draft.action)
      _actionStep(draft, fromAttempt: laterFrom, action: later),
  ];
}

/// Actions the basic phone path can create.
String? _phoneAction(String action) {
  return switch (action) {
    'close' || 'launch' || 'suspend' || 'notify' => action,
    _ => null,
  };
}

ResponseStep _actionStep(
  RuleDraft draft, {
  required int fromAttempt,
  required String action,
}) {
  final step = ResponseStep(
    fromAttempt: fromAttempt,
    notifyBuddy: draft.buddy,
    explanation: Explanation(
      headline: draft.summary,
      detail: action,
      next: draft.intention,
    ),
  );
  switch (action) {
    case 'close':
      step.block = BlockAction(
        dismiss: true,
        lockoutMinutes: draft.lockoutMinutes,
        suspendPackage: draft.suspendPackage,
        lockoutRestOfDay: draft.lockoutRestOfDay,
        stopMedia: draft.stopMedia,
        abandonAudioFocus: draft.abandonAudioFocus,
      );
    case 'suspend':
      step.block = BlockAction(
        lockoutMinutes: draft.lockoutMinutes,
        suspendPackage: true,
        lockoutRestOfDay: draft.lockoutRestOfDay,
        stopMedia: draft.stopMedia,
        abandonAudioFocus: draft.abandonAudioFocus,
      );
    case 'launch':
      step.block = BlockAction(
        lockoutMinutes: draft.lockoutMinutes,
        suspendPackage: draft.suspendPackage,
        lockoutRestOfDay: draft.lockoutRestOfDay,
        stopMedia: draft.stopMedia,
        abandonAudioFocus: draft.abandonAudioFocus,
      );
    case 'notify':
      step.warn = WarnAction();
    case 'hide':
      if (_isSocialDraft(draft)) {
        step.hideSurface = HideSurfaceAction();
      }
    case 'redirect':
      if (_isSocialDraft(draft)) {
        final socialTarget = draft.targets
            .where((t) => t.extensionId.startsWith('lock-in.extension.social.'))
            .firstOrNull;
        final extId = draft.redirectExtensionId.isNotEmpty
            ? draft.redirectExtensionId
            : (socialTarget?.extensionId ?? '');
        final key = draft.redirectSurfaceKey.isNotEmpty
            ? draft.redirectSurfaceKey
            : 'direct';
        final label = draft.redirectName.isNotEmpty ? draft.redirectName : key;
        step.redirect = RedirectAction(
          target: SelectorRef(
            extensionId: extId,
            kind: 'surface',
            key: key,
            label: label,
          ),
        );
      }
    default:
      break;
  }
  return step;
}

bool _isSocialDraft(RuleDraft draft) {
  return draft.targets.any(
        (t) => t.extensionId.startsWith('lock-in.extension.social.'),
      ) ||
      draft.socialAppExceptions.any(
        (e) => e.extensionId.startsWith('lock-in.extension.social.'),
      ) ||
      draft.redirectExtensionId.startsWith('lock-in.extension.social.');
}

String actionOf(ResponseStep step) {
  if (step.hasHideSurface()) return 'hide';
  if (step.hasDisplayFilter()) return 'suspend';
  if (step.hasRedirect()) return 'redirect';
  if (step.hasWarn()) return 'notify';
  if (step.hasBlock()) {
    if (step.block.dismiss || step.explanation.detail == 'close') {
      return 'close';
    }
    if (step.explanation.detail == 'suspend') {
      return 'suspend';
    }
    return 'launch';
  }
  // Legacy StopMediaAction-only steps repair as launch + stopMedia on save.
  if (step.hasStopMedia()) return 'launch';
  return 'launch';
}
