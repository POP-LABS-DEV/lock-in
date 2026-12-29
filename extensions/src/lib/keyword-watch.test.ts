// @vitest-environment happy-dom
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { type KeywordPolicy, type KeywordReport, watchKeywords } from './keyword-watch';

const smart = { flowId: 'kw', smart: true, terms: ['ecchi'] };
const strict = { ...smart, smart: false };
const cards =
  '<ul><li><a href="/first">clean</a></li><li><a href="/second">clean</a></li><li><a href="/third">clean</a></li></ul>';
const next = () => new Promise<void>((resolve) => setTimeout(resolve, 35));
let watcher: ReturnType<typeof watchKeywords>;
let policy: KeywordPolicy;
const diagnostic = vi.fn();
const redirect = vi.fn();
const cover = vi.fn();
const uncover = vi.fn();
const block = vi.fn(async (_report: KeywordReport) => ({ cause: 'keyword' }));
const load = vi.fn(async () => policy);
const night = vi.fn();

beforeEach(() => {
  vi.clearAllMocks();
  policy = { revision: '1', rules: [smart], packCards: [] };
  document.body.innerHTML = cards;
  cover.mockReturnValue(uncover);
  watcher = watchKeywords({ policy: load, block, cover, redirect, night, diagnostic });
});
afterEach(() => watcher.stop());

describe('live keyword enforcement', () => {
  it('resolves delayed and recycled rows without polling the background or reporting a redirect', async () => {
    await watcher.refresh();
    const item = document.querySelector('li') as HTMLElement;
    const label = item.querySelector('a')?.firstChild as Text;
    label.data = 'Vecchio';
    await vi.waitFor(() => expect(item.hasAttribute('inert')).toBe(true));
    item.style.removeProperty('display');
    await vi.waitFor(() => expect(item.style.display).toBe('none'));
    await next();
    expect(diagnostic).toHaveBeenCalledExactlyOnceWith({
      kind: 'hide',
      source: 'body',
      flowId: 'kw',
    });
    label.data = 'replacement';
    await vi.waitFor(() => expect(item.hasAttribute('inert')).toBe(false));
    expect(item.style.display).toBe('');
    expect(load).toHaveBeenCalledTimes(1);
    expect(block).not.toHaveBeenCalled();
    expect(redirect).not.toHaveBeenCalled();
  });

  it('includes earlier masked items in escalation and never sends body text', async () => {
    await watcher.refresh();
    const [first, second] = document.querySelectorAll('a');
    if (!first || !second) throw new Error('test rows');
    first.textContent = 'myecchi';
    await vi.waitFor(() => expect(first.closest('[inert]')).not.toBeNull());
    second.textContent = 'Vecchio';
    await vi.waitFor(() => expect(cover).toHaveBeenCalledTimes(1));
    const report = block.mock.calls[0]?.[0];
    expect(report).toEqual({
      type: 'content.keywordBlock',
      url: location.href,
      revision: '1',
      check: expect.any(String),
      flowId: 'kw',
      source: 'body',
    });
    expect(watcher.current(report?.check)).toBe(true);
    expect(redirect).toHaveBeenCalledTimes(1);
  });

  it('blocks if the page moves covered media to an external player', async () => {
    document.body.innerHTML = cards.replace('clean', 'ecchi<video></video>');
    await watcher.refresh();
    const player = document.querySelector('video') as HTMLVideoElement;
    expect(player.closest('[inert]')).not.toBeNull();
    document.body.appendChild(player);
    await vi.waitFor(() => expect(cover).toHaveBeenCalledTimes(1));
    expect(block).toHaveBeenCalledTimes(1);
  });

  it('rechecks visibility changes and search input even without a web pack', async () => {
    document.body.innerHTML = '<main style="display:none">ecchi</main>';
    await watcher.refresh();
    expect(block).not.toHaveBeenCalled();
    document.querySelector('main')?.removeAttribute('style');
    await vi.waitFor(() => expect(block).toHaveBeenCalledTimes(1));
    document.body.innerHTML = '<input type="search">';
    await watcher.refresh();
    const input = document.querySelector('input') as HTMLInputElement;
    input.value = 'myecchi';
    input.dispatchEvent(new Event('input', { bubbles: true }));
    await vi.waitFor(() => expect(block).toHaveBeenCalledTimes(2));
    expect(block.mock.calls[1]?.[0].source).toBe('search');
  });

  it('rejects stale policy and block replies even when the URL is unchanged', async () => {
    document.body.innerHTML = cards.replace('clean', 'myecchi');
    const prior = Promise.withResolvers<KeywordPolicy>();
    load.mockReturnValueOnce(prior.promise);
    const old = watcher.refresh();
    await watcher.refresh();
    prior.resolve({ ...policy, rules: [] });
    await old;
    expect(document.querySelector('[inert]')).not.toBeNull();
    const reply = Promise.withResolvers<{ cause: string }>();
    block.mockReturnValueOnce(reply.promise);
    policy = { ...policy, rules: [strict], revision: '2' };
    await watcher.refresh();
    expect(block.mock.calls[0]?.[0].revision).toBe('2');
    expect(cover).toHaveBeenCalledTimes(1);
    policy = { ...policy, rules: [], revision: '3' };
    await watcher.refresh();
    reply.resolve({ cause: 'keyword' });
    await next();
    expect(watcher.current(block.mock.calls[0]?.[0].check)).toBe(false);
    expect(redirect).not.toHaveBeenCalled();
    expect(uncover).toHaveBeenCalledTimes(1);
    expect(document.querySelector('[inert]')).toBeNull();
  });

  it('continues filtering during a failed policy refresh', async () => {
    await watcher.refresh();
    load.mockRejectedValueOnce(new Error('worker restarting'));
    await watcher.refresh();
    const link = document.querySelector('a') as HTMLElement;
    link.textContent = 'myecchi';
    await vi.waitFor(() => expect(link.closest('[inert]')).not.toBeNull());
    expect(block).not.toHaveBeenCalled();
  });

  it('keeps Night in front of a keyword decision', async () => {
    document.body.textContent = 'ecchi';
    block.mockResolvedValueOnce({ cause: 'night' });
    await watcher.refresh();
    await vi.waitFor(() => expect(night).toHaveBeenCalled());
    expect(watcher.awaitingNight()).toBe(true);
    expect(redirect).not.toHaveBeenCalled();
  });
});
