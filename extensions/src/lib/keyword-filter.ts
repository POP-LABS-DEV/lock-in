import { type KeywordBlock, locateKeywords } from './keyword-index';
import { type KeywordItem, ownsActions, resolveItem, unsafeCollection } from './keyword-items';
import type { KeywordRule } from './keywords';

export type KeywordResult =
  | KeywordBlock
  | { kind: 'allow' }
  | { kind: 'hide'; flowId: string; source: 'body' };
type Mask = KeywordItem & {
  display: string;
  priority: string;
  inert: boolean;
  media: HTMLMediaElement[];
};

function block({ flowId }: { flowId: string }): KeywordBlock {
  return { kind: 'block', flowId, source: 'body' };
}

function verified(root: HTMLElement) {
  if (
    !root.isConnected ||
    !root.hasAttribute('inert') ||
    getComputedStyle(root).display !== 'none' ||
    [...root.getClientRects()].some((rect) => rect.width || rect.height) ||
    root.contains(root.ownerDocument.activeElement)
  )
    return false;
  for (const media of root.querySelectorAll<HTMLMediaElement>('audio,video')) {
    if (!media.paused || media === root.ownerDocument.pictureInPictureElement) return false;
  }
  return true;
}

/** Ownership is local to this document. No keyword, original text or marker
 * identifying the match is ever written into the page. */
export class KeywordFilter {
  private readonly masks = new Map<HTMLElement, Mask>();
  constructor(private readonly doc: Document) {}

  contains(node: Node) {
    for (const root of this.masks.keys()) if (root.contains(node)) return true;
    return false;
  }

  private restore(mask: Mask) {
    const { root, display, priority, inert } = mask;
    if (root.style.display === 'none' && !root.hasAttribute('data-lockin-card-hidden')) {
      if (display) root.style.setProperty('display', display, priority);
      else root.style.removeProperty('display');
    }
    if (!inert) root.removeAttribute('inert');
    this.masks.delete(root);
  }

  private conceal(item: KeywordItem) {
    const { root } = item;
    const players = [...root.querySelectorAll<HTMLMediaElement>('audio,video')];
    this.masks.set(root, {
      ...item,
      media: players,
      display: root.style.display,
      priority: root.style.getPropertyPriority('display'),
      inert: root.hasAttribute('inert'),
    });
    const focus = this.doc.activeElement;
    if (focus instanceof HTMLElement && root.contains(focus)) focus.blur();
    root.setAttribute('inert', '');
    root.style.setProperty('display', 'none', 'important');
    for (const media of players) media.pause();
  }

  /** Synchronous: a recycled row is restored, inspected and re-covered before
   * returning to the browser. Untouched masks survive routine mutations. */
  scan(
    rules: KeywordRule[],
    url: string,
    packCards: string[],
    changes?: MutationRecord[],
  ): KeywordResult {
    const fallback = rules[0];
    try {
      for (const mask of this.masks.values()) {
        const { root } = mask;
        if (fallback && changes) {
          for (const player of mask.media) {
            if (!root.contains(player) && (player.isConnected || !player.paused)) {
              player.pause();
              return block(mask);
            }
          }
        }
        if (
          !fallback ||
          !changes ||
          !root.isConnected ||
          changes.some(
            (change) =>
              root.contains(change.target) ||
              (change.type === 'attributes' && change.target.contains(root)) ||
              [...change.addedNodes].some((node) => node.contains(root)),
          )
        )
          this.restore(mask);
        else if (!verified(root) || (changes.length && !ownsActions(root))) return block(mask);
      }
      if (!fallback) return { kind: 'allow' };
      const decision = locateKeywords(this.doc, url, rules);
      if (decision.kind === 'block') return decision;
      const items = new Map<HTMLElement, KeywordItem>(this.masks);
      if (decision.kind === 'items') {
        for (const hit of decision.hits) {
          const item = resolveItem(hit, packCards);
          if (!item) return block(hit);
          items.set(item.root, item);
        }
      }
      const unsafe = unsafeCollection(items);
      if (unsafe) return block(unsafe);
      if (decision.kind === 'allow') return decision;
      const first = decision.hits[0] ?? fallback;
      for (const item of items.values()) {
        if (!this.masks.has(item.root)) this.conceal(item);
      }
      for (const item of items.values()) {
        if (!verified(item.root)) return block(item);
      }
      const remaining = locateKeywords(this.doc, url, rules, true);
      if (remaining.kind === 'block') return remaining;
      return { kind: 'hide', flowId: first.flowId, source: 'body' };
    } catch {
      // Unsupported DOM/layout primitives cannot prove containment.
      return fallback ? block(fallback) : { kind: 'allow' };
    }
  }
}
