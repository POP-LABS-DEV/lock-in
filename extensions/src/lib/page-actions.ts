import { create } from '@bufbuild/protobuf';
import type { ActionStatusReport, PageAction } from '../gen/lockin/browser/v1/wire_pb';
import { ActionStatusReportSchema } from '../gen/lockin/browser/v1/wire_pb';

const DANGEROUS_SELECTORS = new Set([':root', '*', 'body', 'html', 'head', 'script', 'style']);
const UNSAFE_SELECTOR_TOKENS = ['{', '}', ';', '@', '/*', '*/', '\r', '\n', '\0'];

export interface ValidationResult {
  valid: boolean;
  error?: string;
}

export function cssEscapeIdent(value: string): string {
  if (typeof CSS !== 'undefined' && typeof CSS.escape === 'function') {
    return CSS.escape(value);
  }
  return value.replace(/[^a-zA-Z0-9_-]/g, (ch) => `\\${ch}`);
}

function compoundTargetsForbidden(compound: string): boolean {
  const trimmed = compound.trim().toLowerCase();
  if (!trimmed) return true;
  if (trimmed === ':root' || trimmed.startsWith(':root')) return true;
  if (trimmed.startsWith('*')) return true;
  const type = /^[a-z][a-z0-9-]*/.exec(trimmed)?.[0];
  return Boolean(type && DANGEROUS_SELECTORS.has(type));
}

function stripQuotedSelectorText(selector: string): string {
  return selector.replace(/'[^']*'|"[^"]*"/g, '""');
}

export function isSafeCssSelector(selector: string): boolean {
  if (!selector || selector.trim().length === 0) return false;
  const unquoted = stripQuotedSelectorText(selector);
  if (UNSAFE_SELECTOR_TOKENS.some((token) => unquoted.includes(token))) return false;
  if (/url\s*\(/i.test(unquoted)) return false;
  const segments = unquoted.split(',');
  if (segments.length === 0) return false;
  for (const segment of segments) {
    const trimmed = segment.trim();
    if (!trimmed) return false;
    const compounds = trimmed.split(/\s*[>+~]\s*|\s+/).filter(Boolean);
    if (compounds.length === 0) return false;
    if (compounds.some((compound) => compoundTargetsForbidden(compound))) return false;
  }
  return true;
}

export function isDangerousSelector(selector: string): boolean {
  return !isSafeCssSelector(selector);
}

export function validatePageAction(
  action: PageAction,
  nowMs: number = Date.now(),
): ValidationResult {
  // Origin must be HTTPS
  if (!action.origin.startsWith('https://')) {
    return { valid: false, error: 'origin must be HTTPS' };
  }

  // Not expired
  if (action.expiresAtUnixMs <= BigInt(nowMs)) {
    return { valid: false, error: 'action expired' };
  }

  if (action.action.case === 'filterCards') {
    const fc = action.action.value;
    if (!fc.cardSelector.trim() || !isSafeCssSelector(fc.cardSelector)) {
      return { valid: false, error: 'invalid card selector' };
    }
    if (fc.entitySelectors.length === 0 || fc.keys.length === 0) {
      return { valid: false, error: 'filterCards requires entitySelectors and keys' };
    }
    if (fc.entitySelectors.some((sel) => !isSafeCssSelector(sel))) {
      return { valid: false, error: 'invalid entity selector' };
    }
    return { valid: true };
  }

  if (action.action.case === 'control') {
    if (!action.action.value.controlKey.trim()) {
      return { valid: false, error: 'controlKey must not be empty' };
    }
    const controlSelector = action.action.value.params.selector?.trim() ?? '';
    if (controlSelector && !isSafeCssSelector(controlSelector)) {
      return { valid: false, error: 'invalid control selector' };
    }
    const toTemplate = action.action.value.params.to_template?.trim() ?? '';
    if (toTemplate && !(toTemplate.startsWith('/') && !toTemplate.startsWith('//'))) {
      return { valid: false, error: 'invalid rewrite template' };
    }
    return { valid: true };
  }

  // Selector must be non-empty for hide / remove
  const selector =
    action.action.case === 'hide'
      ? action.action.value.selector
      : action.action.case === 'remove'
        ? action.action.value.selector
        : '';
  if (!selector || selector.trim().length === 0) {
    return { valid: false, error: 'selector must not be empty' };
  }

  // Selector must not be dangerous
  if (!isSafeCssSelector(selector)) {
    return { valid: false, error: `dangerous selector: ${selector}` };
  }

  if (action.action.case === 'hide') {
    const ancestor = action.action.value.ancestorSelector.trim();
    if (ancestor && !isSafeCssSelector(ancestor)) {
      return { valid: false, error: `dangerous selector: ${ancestor}` };
    }
  }

  return { valid: true };
}

export function filterActionsForOrigin(actions: PageAction[], origin: string): PageAction[] {
  return actions.filter((action) => action.origin === origin);
}

export interface ApplyResult {
  supported: boolean;
  error?: string;
}

const HIDE_STYLE_ATTR = 'data-lockin-hide-id';

/**
 * Injects or updates a persistent `<style>` rule so dynamic SPA re-renders (such as
 * Instagram's React tree) cannot un-hide a blocked navigation link or feed section.
 */
export function applyPersistentHide(actionId: string, selector: string): boolean {
  const trimmed = selector.trim();
  if (!trimmed || !isSafeCssSelector(trimmed)) return false;
  const host = document.head ?? document.documentElement;
  if (!host) return false;
  const escapedId = cssEscapeIdent(actionId);
  let style = document.querySelector(
    `style[${HIDE_STYLE_ATTR}="${escapedId}"]`,
  ) as HTMLStyleElement | null;
  if (!style) {
    style = document.createElement('style');
    style.setAttribute(HIDE_STYLE_ATTR, actionId);
    host.appendChild(style);
  }
  style.textContent = `${trimmed} { display: none !important; visibility: hidden !important; pointer-events: none !important; }`;
  return true;
}

/** Removes any persistent hide `<style>` tag created for `actionId`. */
export function clearPersistentHide(actionId: string): void {
  const escapedId = cssEscapeIdent(actionId);
  document.querySelector(`style[${HIDE_STYLE_ATTR}="${escapedId}"]`)?.remove();
}

/** Removes any persistent hide `<style>` tags whose action IDs are no longer active. */
export function clearStalePersistentHides(activeActionIds: Set<string>): void {
  for (const style of document.querySelectorAll(`style[${HIDE_STYLE_ATTR}]`)) {
    const id = style.getAttribute(HIDE_STYLE_ATTR) ?? '';
    if (!activeActionIds.has(id)) style.remove();
  }
}

/**
 * Observes SPA route transitions (`history.pushState`, `history.replaceState`, `popstate`,
 * and throttled DOM mutation checks on `location.href`) and invokes `onRouteChange` whenever
 * the full URL changes. Returns a teardown callback.
 */
export function watchSpaNavigation(
  onRouteChange: (url: string) => void,
  throttleMs = 150,
): () => void {
  let lastUrl = location.href;
  let timer: ReturnType<typeof setTimeout> | null = null;

  const notifyIfChanged = () => {
    const current = location.href;
    if (current === lastUrl) return;
    lastUrl = current;
    onRouteChange(current);
  };

  const scheduleCheck = () => {
    if (timer !== null) return;
    timer = setTimeout(() => {
      timer = null;
      notifyIfChanged();
    }, throttleMs);
  };

  const origPushState = history.pushState.bind(history);
  const origReplaceState = history.replaceState.bind(history);

  history.pushState = function patchedPushState(...args: Parameters<History['pushState']>) {
    origPushState(...args);
    notifyIfChanged();
  };
  history.replaceState = function patchedReplaceState(
    ...args: Parameters<History['replaceState']>
  ) {
    origReplaceState(...args);
    notifyIfChanged();
  };

  window.addEventListener('popstate', notifyIfChanged);
  window.addEventListener('hashchange', notifyIfChanged);
  // Isolated extension worlds do not necessarily share the site's history
  // wrappers. Listen for the browser's own SPA transition where supported.
  const navigation = (window as Window & { navigation?: EventTarget }).navigation;
  navigation?.addEventListener('currententrychange', notifyIfChanged);

  let observer: MutationObserver | null = null;
  if (typeof MutationObserver !== 'undefined' && document.documentElement) {
    observer = new MutationObserver(() => {
      if (location.href !== lastUrl) scheduleCheck();
    });
    observer.observe(document.documentElement, { childList: true, subtree: true });
  }

  return () => {
    history.pushState = origPushState;
    history.replaceState = origReplaceState;
    window.removeEventListener('popstate', notifyIfChanged);
    window.removeEventListener('hashchange', notifyIfChanged);
    navigation?.removeEventListener('currententrychange', notifyIfChanged);
    observer?.disconnect();
    if (timer !== null) clearTimeout(timer);
  };
}

export function applyPageAction(action: PageAction): ApplyResult {
  const selector =
    action.action.case === 'hide'
      ? action.action.value.selector
      : action.action.case === 'remove'
        ? action.action.value.selector
        : '';

  if (action.action.case === 'hide') {
    const elements = document.querySelectorAll(selector);
    if (elements.length === 0) {
      // Still install persistent CSS if safe, or report selector not found for strict callers.
      return { supported: false, error: 'selector not found' };
    }
    applyPersistentHide(action.id, selector);
    for (const el of elements) {
      (el as HTMLElement).style.setProperty('display', 'none', 'important');
    }
    return { supported: true };
  }

  const element = document.querySelector(selector) as HTMLElement | null;
  if (!element) {
    return { supported: false, error: 'selector not found' };
  }

  if (action.action.case === 'remove') {
    element.remove();
    return { supported: true };
  }

  return { supported: false, error: 'unknown action type' };
}

export function createActionStatusReport(
  actionId: string,
  supported: boolean,
  error?: string,
): ActionStatusReport {
  return create(ActionStatusReportSchema, {
    actionId,
    supported,
    error: error ?? '',
  });
}
