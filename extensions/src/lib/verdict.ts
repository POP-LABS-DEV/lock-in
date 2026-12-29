import { Decision, type Verdict } from '../gen/lockin/policy/v1/verdict_pb';

export function blockMessage(verdict: Verdict): string | null {
  if (verdict.decision !== Decision.BLOCK) {
    return null;
  }
  return verdict.explanation?.headline || 'Lock-In blocked this page.';
}
