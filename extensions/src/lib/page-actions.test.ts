// @vitest-environment happy-dom
import { create } from '@bufbuild/protobuf';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { PageAction } from '../gen/lockin/browser/v1/wire_pb';
import {
  HideElementSchema,
  PageActionSchema,
  RemoveElementSchema,
} from '../gen/lockin/browser/v1/wire_pb';

// Import the validation and storage functions we'll create
import {
  applyPageAction,
  applyPersistentHide,
  clearPersistentHide,
  filterActionsForOrigin,
  isDangerousSelector,
  isSafeCssSelector,
  validatePageAction,
  watchSpaNavigation,
} from './page-actions';

// Mock browser APIs
const mockBrowser = {
  runtime: {
    sendMessage: vi.fn(),
  },
  storage: {
    local: {
      get: vi.fn(),
      set: vi.fn(),
    },
  },
};

vi.stubGlobal('browser', mockBrowser);

describe('page-actions validation', () => {
  const now = Date.now();
  const future = now + 3600_000; // 1 hour from now
  const past = now - 3600_000; // 1 hour ago

  function makeAction(overrides: Partial<PageAction> = {}): PageAction {
    return create(PageActionSchema, {
      id: 'action-1',
      origin: 'https://example.com',
      revision: 1n,
      expiresAtUnixMs: BigInt(future),
      action: { case: 'hide', value: create(HideElementSchema, { selector: '.ad-banner' }) },
      ...overrides,
    });
  }

  it('accepts a valid hide action', () => {
    const action = makeAction();
    const result = validatePageAction(action, now);
    expect(result.valid).toBe(true);
    expect(result.error).toBeUndefined();
  });

  it('accepts a valid remove action', () => {
    const action = makeAction({
      action: { case: 'remove', value: create(RemoveElementSchema, { selector: '.popup' }) },
    });
    const result = validatePageAction(action, now);
    expect(result.valid).toBe(true);
  });

  it('rejects non-HTTPS origin', () => {
    const action = makeAction({ origin: 'http://example.com' });
    const result = validatePageAction(action, now);
    expect(result.valid).toBe(false);
    expect(result.error).toBe('origin must be HTTPS');
  });

  it('rejects empty selector', () => {
    const action = makeAction({
      action: { case: 'hide', value: create(HideElementSchema, { selector: '' }) },
    });
    const result = validatePageAction(action, now);
    expect(result.valid).toBe(false);
    expect(result.error).toBe('selector must not be empty');
  });

  it('rejects dangerous selector: *', () => {
    const action = makeAction({
      action: { case: 'hide', value: create(HideElementSchema, { selector: '*' }) },
    });
    const result = validatePageAction(action, now);
    expect(result.valid).toBe(false);
    expect(result.error).toContain('dangerous selector');
  });

  it('rejects dangerous selector: body', () => {
    const action = makeAction({
      action: { case: 'hide', value: create(HideElementSchema, { selector: 'body' }) },
    });
    const result = validatePageAction(action, now);
    expect(result.valid).toBe(false);
    expect(result.error).toContain('dangerous selector');
  });

  it('rejects dangerous selector: html', () => {
    const action = makeAction({
      action: { case: 'hide', value: create(HideElementSchema, { selector: 'html' }) },
    });
    const result = validatePageAction(action, now);
    expect(result.valid).toBe(false);
    expect(result.error).toContain('dangerous selector');
  });

  it('rejects dangerous selector: head', () => {
    const action = makeAction({
      action: { case: 'hide', value: create(HideElementSchema, { selector: 'head' }) },
    });
    const result = validatePageAction(action, now);
    expect(result.valid).toBe(false);
    expect(result.error).toContain('dangerous selector');
  });

  it('rejects dangerous selector: script', () => {
    const action = makeAction({
      action: { case: 'hide', value: create(HideElementSchema, { selector: 'script' }) },
    });
    const result = validatePageAction(action, now);
    expect(result.valid).toBe(false);
    expect(result.error).toContain('dangerous selector');
  });

  it('rejects dangerous selector: style', () => {
    const action = makeAction({
      action: { case: 'hide', value: create(HideElementSchema, { selector: 'style' }) },
    });
    const result = validatePageAction(action, now);
    expect(result.valid).toBe(false);
    expect(result.error).toContain('dangerous selector');
  });

  it('rejects expired action', () => {
    const action = makeAction({ expiresAtUnixMs: BigInt(past) });
    const result = validatePageAction(action, now);
    expect(result.valid).toBe(false);
    expect(result.error).toBe('action expired');
  });

  it('detects dangerous selectors case-insensitively', () => {
    expect(isDangerousSelector('BODY')).toBe(true);
    expect(isDangerousSelector('Html')).toBe(true);
    expect(isDangerousSelector('  script  ')).toBe(true);
    expect(isSafeCssSelector('.ad-banner')).toBe(true);
    expect(isSafeCssSelector('a[href="/reels/"]')).toBe(true);
    expect(isSafeCssSelector("a[href^='/@']")).toBe(true);
    expect(isSafeCssSelector('body .ad')).toBe(false);
    expect(isSafeCssSelector(':root')).toBe(false);
    expect(isSafeCssSelector('div { background: url(https://evil) }')).toBe(false);
    expect(isSafeCssSelector('div; color:red')).toBe(false);
  });
});

describe('filterActionsForOrigin', () => {
  const now = Date.now();
  const future = now + 3600_000;

  function makeAction(id: string, origin: string, selector: string): PageAction {
    return create(PageActionSchema, {
      id,
      origin,
      revision: 1n,
      expiresAtUnixMs: BigInt(future),
      action: { case: 'hide', value: create(HideElementSchema, { selector }) },
    });
  }

  it('returns actions matching the origin', () => {
    const actions = [
      makeAction('a1', 'https://example.com', '.ad'),
      makeAction('a2', 'https://example.com', '.popup'),
      makeAction('a3', 'https://other.com', '.banner'),
    ];
    const filtered = filterActionsForOrigin(actions, 'https://example.com');
    expect(filtered.map((a) => a.id)).toEqual(['a1', 'a2']);
  });

  it('returns empty array for non-matching origin', () => {
    const actions = [makeAction('a1', 'https://example.com', '.ad')];
    const filtered = filterActionsForOrigin(actions, 'https://other.com');
    expect(filtered).toEqual([]);
  });
});

describe('applyPageAction', () => {
  let container: HTMLDivElement;

  beforeEach(() => {
    container = document.createElement('div');
    container.innerHTML = `
      <div class="ad-banner">Ad</div>
      <div class="content">Content</div>
      <div class="popup">Popup</div>
    `;
    document.body.appendChild(container);
  });

  afterEach(() => {
    container.remove();
    vi.clearAllMocks();
  });

  it('hides element with display: none !important', () => {
    const action = create(PageActionSchema, {
      id: 'action-1',
      origin: 'https://example.com',
      revision: 1n,
      expiresAtUnixMs: BigInt(Date.now() + 3600_000),
      action: { case: 'hide', value: create(HideElementSchema, { selector: '.ad-banner' }) },
    });

    const result = applyPageAction(action);
    expect(result.supported).toBe(true);

    const ad = container.querySelector('.ad-banner') as HTMLElement;
    expect(ad.style.display).toBe('none');
    expect(ad.style.getPropertyPriority('display')).toBe('important');
  });

  it('removes element from DOM', () => {
    const action = create(PageActionSchema, {
      id: 'action-2',
      origin: 'https://example.com',
      revision: 1n,
      expiresAtUnixMs: BigInt(Date.now() + 3600_000),
      action: { case: 'remove', value: create(RemoveElementSchema, { selector: '.popup' }) },
    });

    const result = applyPageAction(action);
    expect(result.supported).toBe(true);

    const popup = container.querySelector('.popup');
    expect(popup).toBeNull();
  });

  it('reports not supported when selector not found', () => {
    const action = create(PageActionSchema, {
      id: 'action-3',
      origin: 'https://example.com',
      revision: 1n,
      expiresAtUnixMs: BigInt(Date.now() + 3600_000),
      action: { case: 'hide', value: create(HideElementSchema, { selector: '.nonexistent' }) },
    });

    const result = applyPageAction(action);
    expect(result.supported).toBe(false);
    expect(result.error).toBe('selector not found');
  });

  it('installs and clears persistent hide style rules across re-renders', () => {
    expect(applyPersistentHide('ig-reels', 'a[href="/reels/"]')).toBe(true);
    const style = document.querySelector('style[data-lockin-hide-id="ig-reels"]');
    expect(style).not.toBeNull();
    expect(style?.textContent).toContain('a[href="/reels/"]');
    expect(style?.textContent).toContain('display: none !important');

    expect(applyPersistentHide('bad', 'body')).toBe(false);

    clearPersistentHide('ig-reels');
    expect(document.querySelector('style[data-lockin-hide-id="ig-reels"]')).toBeNull();
  });

  it('watches SPA pushState and replaceState route transitions', () => {
    const seen: string[] = [];
    const stop = watchSpaNavigation((url) => seen.push(url), 10);
    try {
      history.pushState({}, '', '/reels/');
      history.pushState({}, '', '/reels/');
      history.replaceState({}, '', '/direct/inbox/');
      expect(seen.length).toBe(2);
      expect(seen[0]).toContain('/reels/');
      expect(seen[1]).toContain('/direct/inbox/');
    } finally {
      stop();
    }
  });
});
