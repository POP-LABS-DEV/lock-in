import { KeywordFilter, type KeywordResult } from './keyword-filter';
import type { KeywordRule } from './keywords';

export interface KeywordPolicy {
  revision: string;
  rules: KeywordRule[];
  packCards: string[];
}

export interface KeywordReport {
  type: 'content.keywordBlock';
  url: string;
  revision: string;
  check: string;
  flowId: string;
  source: string;
}

interface Hooks {
  policy: (url: string) => Promise<KeywordPolicy | undefined>;
  block: (
    report: KeywordReport,
  ) => Promise<{ stale?: boolean; cause?: string; headline?: string } | undefined>;
  cover: () => () => void;
  redirect: (response: unknown) => void;
  night: (headline: string) => void;
  diagnostic: (result: Exclude<KeywordResult, { kind: 'allow' }>) => void;
}

const attributes = [
  'class',
  'style',
  'hidden',
  'open',
  'inert',
  'aria-hidden',
  'aria-controls',
  'aria-owns',
  'popovertarget',
  'id',
  'role',
  'email',
  'data-hovercard-id',
  'value',
  'name',
  'type',
  'title',
  'aria-label',
  'aria-labelledby',
  'autoplay',
  'src',
  'href',
  'tabindex',
  'contenteditable',
  'aria-current',
];

/** One policy fetch per route/revision. DOM and input text never leave this
 * document. A block must still be current when the background checks back. */
export function watchKeywords(hooks: Hooks) {
  const filter = new KeywordFilter(document);
  let generation = 0;
  let policy: KeywordPolicy | undefined;
  let url = '';
  let check = '';
  let night = false;
  let uncover: (() => void) | undefined;
  let retry: number | undefined;
  let frame: number | undefined;
  let timeout: number | undefined;
  let changes: MutationRecord[] = [];
  let previous = '';
  const observer = new MutationObserver((records) => {
    changes = changes.concat(records);
    schedule();
  });

  function cancel() {
    if (frame !== undefined) cancelAnimationFrame(frame);
    clearTimeout(timeout);
    frame = undefined;
    changes = [];
  }

  function schedule() {
    if (!policy?.rules.length || check || frame !== undefined) return;
    frame = requestAnimationFrame(run);
    // rAF can stop in a background tab with active audio.
    timeout = window.setTimeout(run, 100);
  }

  function run() {
    if (url !== location.href) {
      void refresh();
      return;
    }
    const batch = changes.concat(observer.takeRecords());
    cancel();
    scan(batch);
  }

  function scan(batch?: MutationRecord[]) {
    if (!policy || check) return;
    observer.disconnect();
    // Undo a superseded curtain only inside this synchronous recheck.
    uncover?.();
    uncover = undefined;
    const result = filter.scan(policy.rules, url, policy.packCards, batch);
    if (result.kind !== 'allow') {
      const key = `${result.kind}:${result.flowId}:${result.source}`;
      if (previous !== key) hooks.diagnostic(result);
      previous = key;
    }
    if (result.kind === 'block') {
      uncover = hooks.cover();
      check = crypto.getRandomValues(new Uint32Array(4)).join('-');
      void report({
        type: 'content.keywordBlock',
        check,
        url,
        revision: policy.revision,
        flowId: result.flowId,
        source: result.source,
      });
    } else if (policy.rules.length) {
      observer.observe(document, {
        subtree: true,
        childList: true,
        characterData: true,
        attributes: true,
        attributeFilter: attributes,
      });
    }
  }

  function current(id: unknown) {
    return Boolean(check && check === id && location.href === url);
  }

  async function report(message: KeywordReport) {
    const response = await hooks.block(message).catch(() => undefined);
    if (!current(message.check)) return;
    if (!response || response.stale) {
      retry = window.setTimeout(refresh, response ? 100 : 1000);
    } else if (response.cause === 'night') {
      night = true;
      hooks.night(response.headline ?? '');
      uncover?.();
      uncover = undefined;
    } else hooks.redirect(response);
  }

  async function refresh() {
    const request = ++generation;
    clearTimeout(retry);
    const route = location.href;
    check = '';
    night = false;
    // Continue enforcing the last accepted projection while a worker wakes.
    // A new route cannot reuse the previous route's pack selectors.
    if (url !== route && policy) {
      url = route;
      policy = { ...policy, packCards: [] };
      cancel();
      scan();
    }
    const next = await hooks.policy(route).catch(() => undefined);
    if (request !== generation) return;
    if (route !== location.href) {
      void refresh();
      return;
    }
    if (!next) {
      retry = window.setTimeout(refresh, 1000);
      return;
    }
    check = '';
    cancel();
    url = route;
    policy = next;
    previous = '';
    scan();
  }

  function onPlay(event: Event) {
    if (!(event.target instanceof HTMLMediaElement)) return;
    if (check || filter.contains(event.target)) event.target.pause();
    schedule();
  }
  const events = [
    'input',
    'change',
    'toggle',
    'transitionend',
    'animationend',
    'load',
    'focusin',
    'pointerover',
    'scrollend',
    'contentvisibilityautostatechange',
    'fullscreenchange',
  ];
  for (const name of events) document.addEventListener(name, schedule, true);
  document.addEventListener('play', onPlay, true);
  window.addEventListener('resize', schedule);
  return {
    refresh,
    current,
    awaitingNight: () => night,
    stop() {
      generation++;
      check = '';
      cancel();
      clearTimeout(retry);
      observer.disconnect();
      for (const name of events) document.removeEventListener(name, schedule, true);
      document.removeEventListener('play', onPlay, true);
      window.removeEventListener('resize', schedule);
    },
  };
}
