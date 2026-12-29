import { create } from '@bufbuild/protobuf';
import { describe, expect, it } from 'vitest';
import { SelectorRefSchema } from '../gen/lockin/extension/v1/selector_pb';
import { type Flow, FlowSchema } from '../gen/lockin/policy/v1/flow_pb';
import { ExplanationSchema } from '../gen/lockin/policy/v1/response_pb';
import { Decision, VerdictSchema } from '../gen/lockin/policy/v1/verdict_pb';
import { isFailClosedView, resolvePage } from './enforce';

const WEB = 'lockin.builtin.web';

function hostFlow(id: string, key: string): Flow {
  return create(FlowSchema, {
    id,
    enabled: true,
    explanation: create(ExplanationSchema, { headline: `${id} is blocked.` }),
    selects: [create(SelectorRefSchema, { extensionId: WEB, kind: 'host', key })],
  });
}

describe('resolvePage', () => {
  it('keeps a local block when the host does not answer', async () => {
    const view = await resolvePage(
      [hostFlow('reddit', 'reddit.com')],
      'https://reddit.com/',
      true,
      async () => null,
    );
    expect(view.shouldBlock).toBe(true);
    expect(view.headline).toBe('reddit is blocked.');
  });

  it('trusts the host when a cached block is no longer a block', async () => {
    const view = await resolvePage(
      [hostFlow('reddit', 'reddit.com')],
      'https://reddit.com/',
      true,
      async () => create(VerdictSchema, { decision: Decision.ALLOW, flowId: 'reddit' }),
    );
    expect(view.shouldBlock).toBe(false);
  });

  it('trusts an allow on a list the host has checked', async () => {
    const list = create(FlowSchema, {
      id: 'adult',
      enabled: true,
      selects: [create(SelectorRefSchema, { extensionId: WEB, kind: 'list', key: 'adult' })],
    });
    const view = await resolvePage([list], 'https://example.com/', true, async () =>
      create(VerdictSchema, { decision: Decision.ALLOW }),
    );
    expect(view.shouldBlock).toBe(false);
  });

  it('keeps a blocklist fail-closed when the host has no list verdict', async () => {
    const list = create(FlowSchema, {
      id: 'adult',
      enabled: true,
      selects: [create(SelectorRefSchema, { extensionId: WEB, kind: 'list', key: 'adult' })],
    });
    const down = await resolvePage([list], 'https://example.com/', false, async () => null);
    expect(down.shouldBlock).toBe(true);
    expect(down.detail).toBe('Lock-In can’t complete a required site or page check right now.');
    const up = await resolvePage([list], 'https://example.com/', true, async () => null);
    expect(up.shouldBlock).toBe(true);
    expect(isFailClosedView(up)).toBe(true);
  });

  it('waits for connection on first load instead of falsely failing closed', async () => {
    const list = create(FlowSchema, {
      id: 'adult',
      enabled: true,
      selects: [create(SelectorRefSchema, { extensionId: WEB, kind: 'list', key: 'adult' })],
    });
    let waited = 0;
    const allowed = await resolvePage(
      [list],
      'https://example.com/',
      false,
      async () => create(VerdictSchema, { decision: Decision.ALLOW }),
      [],
      [],
      [],
      async () => {
        waited += 1;
        return true;
      },
    );
    expect(waited).toBe(1);
    expect(allowed.shouldBlock).toBe(false);

    const blocked = await resolvePage(
      [list],
      'https://blocked.example/',
      false,
      async () =>
        create(VerdictSchema, {
          decision: Decision.BLOCK,
          flowId: 'adult',
          explanation: create(ExplanationSchema, { headline: 'Blocked by adult list.' }),
        }),
      [],
      [],
      [],
      async () => true,
    );
    expect(blocked.shouldBlock).toBe(true);
    expect(blocked.headline).toBe('Blocked by adult list.');
    expect(isFailClosedView(blocked)).toBe(false);
  });

  it('retries once when a fail-closed check drops during startup reconnect', async () => {
    const list = create(FlowSchema, {
      id: 'adult',
      enabled: true,
      selects: [create(SelectorRefSchema, { extensionId: WEB, kind: 'list', key: 'adult' })],
    });
    let calls = 0;
    const allowed = await resolvePage(
      [list],
      'https://example.com/',
      true,
      async () => {
        calls += 1;
        return calls === 1 ? null : create(VerdictSchema, { decision: Decision.ALLOW });
      },
      [],
      [],
      [],
      async () => true,
    );
    expect(calls).toBe(2);
    expect(allowed.shouldBlock).toBe(false);
  });

  it('still fails closed when waiting times out or the retry gets no verdict', async () => {
    const list = create(FlowSchema, {
      id: 'adult',
      enabled: true,
      selects: [create(SelectorRefSchema, { extensionId: WEB, kind: 'list', key: 'adult' })],
    });
    const timedOut = await resolvePage(
      [list],
      'https://example.com/',
      false,
      async () => create(VerdictSchema, { decision: Decision.ALLOW }),
      [],
      [],
      [],
      async () => false,
    );
    expect(timedOut.shouldBlock).toBe(true);
    expect(isFailClosedView(timedOut)).toBe(true);

    const retryFailed = await resolvePage(
      [list],
      'https://example.com/',
      true,
      async () => null,
      [],
      [],
      [],
      async () => true,
    );
    expect(retryFailed.shouldBlock).toBe(true);
    expect(isFailClosedView(retryFailed)).toBe(true);
  });

  it('keeps a cached host block offline without waiting for connection', async () => {
    let waited = 0;
    const view = await resolvePage(
      [hostFlow('reddit', 'reddit.com')],
      'https://reddit.com/',
      false,
      async () => null,
      [],
      [],
      [],
      async () => {
        waited += 1;
        return true;
      },
    );
    expect(waited).toBe(0);
    expect(view.shouldBlock).toBe(true);
    expect(view.headline).toBe('reddit is blocked.');
    expect(isFailClosedView(view)).toBe(false);
  });
});
