// @vitest-environment happy-dom

import { afterEach, expect, it, vi } from 'vitest';
import { clearNightCover, showNightCover } from './night-cover';

afterEach(() => {
  clearNightCover();
  document.body.replaceChildren();
  vi.restoreAllMocks();
});

it('covers an open tab in place and preserves its unsaved draft at wake or disarm', () => {
  const draft = document.createElement('textarea');
  document.body.append(draft);
  draft.value = 'An unsaved draft';
  const page = location.href;
  const originalCount = document.documentElement.childElementCount;
  const opened = vi.spyOn(HTMLDialogElement.prototype, 'showModal');
  const closed = vi.spyOn(HTMLDialogElement.prototype, 'close');

  showNightCover('Night Contract is on until 7:00 AM');
  showNightCover('Night Contract is on until 8:00 AM');
  expect(opened).toHaveBeenCalledTimes(1);
  expect(document.documentElement.childElementCount).toBe(originalCount + 1);
  expect(location.href).toBe(page);
  expect(draft.isConnected).toBe(true);

  clearNightCover();
  expect(closed).toHaveBeenCalledTimes(1);
  expect(document.documentElement.childElementCount).toBe(originalCount);
  expect(document.querySelector('textarea')).toBe(draft);
  expect(draft.value).toBe('An unsaved draft');
  expect(location.href).toBe(page);
});

it('re-attaches the night cover if page scripts remove it while active', async () => {
  showNightCover('Night Contract is on until 7:00 AM');
  const attached = document.documentElement.lastElementChild;
  expect(attached).not.toBeNull();
  attached?.remove();
  await Promise.resolve();
  expect(document.documentElement.lastElementChild).not.toBe(attached);
  expect(document.documentElement.childElementCount).toBeGreaterThan(0);
  const restored = [...document.documentElement.children].find(
    (el) => el !== document.body && el !== document.head,
  );
  expect(restored?.isConnected).toBe(true);
});
