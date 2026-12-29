import { create } from '@bufbuild/protobuf';
import { describe, expect, it } from 'vitest';
import { ExplanationSchema } from '../gen/lockin/policy/v1/response_pb';
import { Decision, VerdictSchema } from '../gen/lockin/policy/v1/verdict_pb';
import { blockMessage } from './verdict';

describe('blockMessage', () => {
  it('uses the flow explanation when a flow blocks', () => {
    const verdict = create(VerdictSchema, {
      decision: Decision.BLOCK,
      flowId: 'reddit',
      explanation: create(ExplanationSchema, { headline: 'Reddit is blocked until 18:00.' }),
    });
    expect(blockMessage(verdict)).toBe('Reddit is blocked until 18:00.');
  });

  it('returns null when the page is allowed', () => {
    expect(blockMessage(create(VerdictSchema, { decision: Decision.ALLOW }))).toBeNull();
  });
});
