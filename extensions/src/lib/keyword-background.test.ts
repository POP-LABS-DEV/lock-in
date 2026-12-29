import { create } from '@bufbuild/protobuf';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { PageActionSchema } from '../gen/lockin/browser/v1/wire_pb';
import { FlowSchema } from '../gen/lockin/policy/v1/flow_pb';
import { KeywordChecks, keywordPolicy } from './keyword-background';
import type { PageView } from './wire';

const url = 'https://example.test/feed';
const flow = create(FlowSchema, { id: 'kw', title: 'Keywords' });
const allow: PageView = { shouldBlock: false, flowId: '', headline: '', detail: '' };
const get = vi.fn(async () => ({ url }));
const sendMessage = vi.fn(async () => true);
const checks = new KeywordChecks();

beforeEach(() => {
  vi.clearAllMocks();
  vi.stubGlobal('browser', { tabs: { get, sendMessage } });
});
afterEach(() => vi.unstubAllGlobals());

describe('top document guard', () => {
  it('uses only current, valid pack hints for this page', () => {
    const action = create(PageActionSchema, {
      id: 'fixture',
      origin: 'https://example.test',
      expiresAtUnixMs: BigInt(Date.now() + 60_000),
      action: {
        case: 'filterCards',
        value: {
          cardSelector: '.item',
          keys: ['sample'],
          entitySelectors: ['a'],
          requiredPathPrefixes: ['/feed'],
        },
      },
    });
    const cards = (target: string) => keywordPolicy(target, '1', [], 'browser', [action]).packCards;
    expect(cards(url)).toEqual(['.item']);
    expect(cards('https://example.test/message')).toEqual([]);
    expect(cards('https://other.test/feed')).toEqual([]);
    action.expiresAtUnixMs = 0n;
    expect(cards(url)).toEqual([]);
  });

  it('requires a current check in the same top document even for an identical URL', async () => {
    const confirm = () => checks.confirm(7, url, 'check', flow, async () => allow);
    get.mockResolvedValueOnce({ url: `${url}#new` });
    expect(await confirm()).toBeNull();
    expect(sendMessage).not.toHaveBeenCalled();
    sendMessage.mockResolvedValueOnce(false);
    expect(await confirm()).toBeNull();
    expect(sendMessage).toHaveBeenCalledWith(
      7,
      { type: 'keyword.current', check: 'check' },
      { frameId: 0 },
    );
    const pending = confirm();
    checks.invalidate(7);
    expect(await pending).toBeNull();
    expect(await confirm()).toMatchObject({ flowId: 'kw', cause: 'keyword', shouldBlock: true });
  });

  it('defers to higher priority page decisions', async () => {
    for (const cause of ['night', 'screen', undefined] as const) {
      const view: PageView = {
        ...allow,
        shouldBlock: true,
        flowId: 'other',
        ...(cause ? { cause } : {}),
      };
      expect(await checks.confirm(3, url, 'check', flow, async () => view)).toBe(view);
    }
  });
});
