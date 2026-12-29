import type { Hit } from './keyword-index';

const ACTION = 'a[href],button,[role="link"],[role="button"],input,video,audio';
const PRIMARY =
  'main,[role="main"],h1,[aria-current="page"],[aria-modal="true"],[contenteditable="true"]';
const ITEM = 'article,[role="article"],li,[role="listitem"],tr,[role="row"]';
const FEED = '[role="feed"],[role="log"],[role="list"],[role="grid"],ol,ul';

export interface KeywordItem {
  root: HTMLElement;
  flowId: string;
  peers: string | null;
}

export function ownsActions(root: HTMLElement): boolean {
  if (
    root.matches(PRIMARY) ||
    root.querySelector(PRIMARY) ||
    root.parentElement?.closest('button,a[href],[role="button"],[role="link"]')
  )
    return false;
  if (
    root.matches('iframe,object,embed,dialog,:fullscreen,video,audio') ||
    root.querySelector('iframe,object,embed,dialog[open],:fullscreen,[popover]') ||
    root.shadowRoot
  )
    return false;
  // An external player or action can remain usable after its label vanishes.
  if (root.id || root.querySelector('[id]')) {
    for (const external of root.ownerDocument.querySelectorAll(
      '[aria-controls],[aria-owns],video[aria-labelledby],audio[aria-labelledby],[popovertarget]',
    )) {
      if (root.contains(external)) continue;
      for (const attr of ['aria-controls', 'aria-owns', 'aria-labelledby', 'popovertarget']) {
        for (const id of external.getAttribute(attr)?.split(/\s+/) ?? []) {
          if (root.contains(root.ownerDocument.getElementById(id))) return false;
        }
      }
    }
  }
  for (const action of [
    root,
    ...root.querySelectorAll('[aria-controls],[aria-owns],[popovertarget]'),
  ]) {
    for (const attr of ['aria-controls', 'aria-owns', 'popovertarget']) {
      for (const id of action.getAttribute(attr)?.split(/\s+/) ?? []) {
        if (!root.contains(root.ownerDocument.getElementById(id))) return false;
      }
    }
  }
  return true;
}

function peerSelector(el: HTMLElement, packCards: string[]): string | null {
  const parent = el.parentElement;
  if (!parent || el.matches(PRIMARY)) return null;
  for (const selector of packCards) {
    try {
      if (el.matches(selector) && (el.matches(ACTION) || el.querySelector(ACTION))) return selector;
    } catch {
      /* Invalid pack hints cannot establish a boundary. */
    }
  }
  if (
    el.matches('tr,[role="row"]') &&
    el.closest('[role="grid"],[role="treegrid"],table') &&
    (el.querySelector(ACTION) || el.hasAttribute('tabindex'))
  )
    return 'tr,[role="row"]';
  if (
    el.matches('article,[role="article"],li,[role="listitem"]') &&
    (el.querySelector(ACTION) || parent.matches('[role="log"],[role="feed"]'))
  ) {
    return el.matches('article,[role="article"]')
      ? 'article,[role="article"]'
      : 'li,[role="listitem"]';
  }
  // For untyped cards require a collection and a primary link plus separate
  // preview/control. A repeated div or a lone headline isn't an item.
  if (parent.matches(FEED) && el.querySelector('a[href]') && el.querySelector('img,video,button')) {
    return el.localName;
  }
  return null;
}

export function resolveItem(hit: Hit, packCards: string[]): KeywordItem | null {
  const { start, end, flowId } = hit;
  const first = start.parentElement;
  if (!first || first.closest('h1,[contenteditable="true"],[role="search"],search')) return null;
  const chip = first.closest<HTMLElement>('[email],[data-hovercard-id]');
  if (
    chip?.contains(end) &&
    !chip.closest(
      'li,tr,[role="listitem"],[role="row"],[role="feed"],[role="log"],[role="grid"]',
    ) &&
    chip.matches('span[email],button[email],[role="button"][data-hovercard-id]') &&
    (chip.closest('header,[role="group"],[role="listbox"]') ||
      chip.matches('[email][data-hovercard-id]')) &&
    chip.matches('[role="button"],button,[data-hovercard-id]') &&
    !chip.querySelector('img,video,audio') &&
    ownsActions(chip)
  ) {
    return { root: chip, flowId, peers: null };
  }
  for (
    let root: HTMLElement | null = first;
    root && root !== start.ownerDocument.body;
    root = root.parentElement
  ) {
    if (!root.contains(end)) continue;
    const peers = peerSelector(root, packCards);
    if (!peers) continue;
    if (!ownsActions(root)) return null;
    // Never hide a nested fragment of a larger actionable item.
    if (root.parentElement?.closest(ITEM)) return null;
    if (
      root.matches('article,[role="article"]') &&
      !root.parentElement?.matches(FEED) &&
      root.querySelector('main,header,p,[role="document"],[itemprop="articleBody"]')
    )
      return null;
    return { root, flowId, peers };
  }
  return null;
}

/** Count distinct visible siblings, including our own already-covered rows.
 * Two hits in five is mixed. Two in four or more than half is dominant.
 * Singletons cannot establish independent cards; chips are not a feed. */
export function unsafeCollection(items: Map<HTMLElement, KeywordItem>): KeywordItem | undefined {
  const groups = new Map<HTMLElement, Map<string, KeywordItem[]>>();
  for (const item of items.values()) {
    if (!item.peers) continue;
    const parent = item.root.parentElement;
    if (!parent) return item;
    let group = groups.get(parent);
    if (!group) {
      group = new Map();
      groups.set(parent, group);
    }
    const matches = group.get(item.peers) ?? [];
    matches.push(item);
    group.set(item.peers, matches);
  }
  for (const [parent, group] of groups) {
    for (const [selector, matches] of group) {
      let total = 0;
      for (const peer of parent.children) {
        if (!(peer instanceof HTMLElement) || !peer.matches(selector)) continue;
        if (
          items.has(peer) ||
          (getComputedStyle(peer).display !== 'none' &&
            getComputedStyle(peer).visibility !== 'hidden')
        )
          total++;
      }
      if (total < 2 || (matches.length >= 2 && matches.length * 2 >= total)) return matches[0];
    }
  }
  return undefined;
}
