import { fromJson, type JsonValue } from '@bufbuild/protobuf';
import {
  type PageAction,
  PageActionSchema,
  type WebAppPack,
  WebAppPackSchema,
} from '../gen/lockin/browser/v1/wire_pb';
import { isPairingUrl } from '../lib/connection';
import { detectAlternativeFrontend } from '../lib/frontends';
import { watchKeywords } from '../lib/keyword-watch';
import { clearNightCover, showNightCover } from '../lib/night-cover';
import {
  applyPersistentHide,
  clearStalePersistentHides,
  isSafeCssSelector,
  watchSpaNavigation,
} from '../lib/page-actions';
import {
  applyFilterCards,
  applyTextAncestorHide,
  applyWebControl,
  clearStaleWebPackEffects,
  extractDomSelectors,
  type PackSelectorHit,
  pathMatchesAnyPrefix,
  probeCallSignals,
} from '../lib/web-packs';
import { contentMayNavigateTo } from '../lib/wire';

const USAGE_TICK_MS = 5000;
const DOM_RESCAN_DEBOUNCE_MS = 250;

let _isPrivateContext = false;
let nightRevision = 0;
const reportedOrigins = new Set<string>();
let activeActions: PageAction[] = [];
let activeWebPacks: WebAppPack[] = [];
let lastDomSelectorKey = '';
const activeCallKeys = new Map<string, { lastReportedAt: number; target: string }>();

export default defineContentScript({
  matches: ['<all_urls>'],
  allFrames: true,
  // Start with a complete DOM, without waiting for images or idle time.
  runAt: 'document_end',
  main() {
    const isTopFrame = window === window.top;
    if (isTopFrame && isPairingUrl(location.href)) {
      void browser.runtime.sendMessage({ pairingUrl: location.href });
      return;
    }

    let domRescanTimer: ReturnType<typeof setTimeout> | null = null;

    const runDynamicDomPass = () => {
      applyDynamicActions();
      if (window === window.top && activeWebPacks.length > 0) {
        const selectors = extractDomSelectors(
          activeWebPacks,
          document,
          location.hostname,
          location.pathname,
        );
        const key = selectors
          .map((s) => `${s.extensionId}:${s.kind}:${s.key}`)
          .sort()
          .join('|');
        if (key !== lastDomSelectorKey && selectors.length > 0) {
          lastDomSelectorKey = key;
          void evaluateCurrentUrl(selectors);
        }
        reportCallSignals(false);
      }
    };

    const scheduleDomRescan = () => {
      if (domRescanTimer !== null) return;
      domRescanTimer = setTimeout(() => {
        domRescanTimer = null;
        runDynamicDomPass();
      }, DOM_RESCAN_DEBOUNCE_MS);
    };

    const keywords = isTopFrame
      ? watchKeywords({
          policy: (url) => browser.runtime.sendMessage({ type: 'content.keywordRules', url }),
          block: (report) => browser.runtime.sendMessage(report),
          cover: coverPageBeforeRedirect,
          redirect: (result) => void maybeRedirect(result),
          night: (headline) => {
            nightRevision++;
            showNightCover(headline);
          },
          diagnostic: ({ kind, flowId, source }) =>
            console.debug('LOCKIN_EXTENSION keyword', { flowId, source, outcome: kind }),
        })
      : null;
    const reevaluatePage = (refreshKeywords = true) => {
      lastDomSelectorKey = '';
      void fetchAndApplyPageActions().then(() => {
        const selectors =
          window === window.top && activeWebPacks.length > 0
            ? extractDomSelectors(activeWebPacks, document, location.hostname, location.pathname)
            : [];
        lastDomSelectorKey = selectors
          .map((s) => `${s.extensionId}:${s.kind}:${s.key}`)
          .sort()
          .join('|');
        void evaluateCurrentUrl(selectors);
        reportCallSignals(false);
      });
      if (refreshKeywords) void keywords?.refresh();
      void reportDetectedFrontend();
    };

    browser.runtime.onMessage.addListener((message, _sender, sendResponse) => {
      if (message?.type === 'keyword.current') {
        sendResponse(keywords?.current(message.check) ?? false);
        return;
      }
      if (message?.type === 'keyword.refresh') {
        void keywords?.refresh();
        return;
      }
      if (message?.type === 'frame.block') {
        coverPageBeforeRedirect();
        try {
          window.stop();
        } catch {
          /* ignore */
        }
        if (window !== window.top) {
          try {
            location.replace('about:blank');
          } catch {
            /* ignore */
          }
        }
        return;
      }
      if (!isTopFrame) return;
      if (message?.type !== 'night.cover') return;
      nightRevision++;
      if (typeof message.headline === 'string') {
        showNightCover(message.headline);
      } else {
        clearNightCover();
        if (keywords?.awaitingNight()) void keywords.refresh();
      }
    });

    if (!isTopFrame) {
      return;
    }

    if (typeof MutationObserver !== 'undefined' && document.documentElement) {
      const domObserver = new MutationObserver(() => {
        if (activeActions.length > 0 || activeWebPacks.length > 0) {
          scheduleDomRescan();
        }
      });
      domObserver.observe(document.documentElement, { childList: true, subtree: true });
    }

    // Local matching needs neither a usage report nor a private-window lookup.
    if (!keywords) return;
    void keywords.refresh();
    void detectPrivateContext().then(() => {
      reevaluatePage(false);
      reportUsage();
      setInterval(() => {
        reportUsage();
        reportCallSignals(true);
      }, USAGE_TICK_MS);
    });

    watchSpaNavigation(() => {
      reevaluatePage();
    });

    document.addEventListener('visibilitychange', () => {
      if (document.visibilityState === 'visible') {
        reevaluatePage();
      }
    });
    window.addEventListener('pageshow', (event) => {
      if (event.persisted) {
        reevaluatePage();
      }
    });
    window.addEventListener('beforeunload', () => {
      // Clear any active web call signal on tab close.
      for (const [k] of activeCallKeys) {
        const [extensionId, signalPrefix] = k.split('|', 2);
        void browser.runtime.sendMessage({
          type: 'appSignal.report',
          extensionId,
          signalPrefix: signalPrefix ?? '',
          active: false,
          target: '',
          elapsedMs: 0,
        });
      }
      activeCallKeys.clear();
    });
  },
});

async function detectPrivateContext(): Promise<void> {
  try {
    const response = await browser.runtime.sendMessage({ type: 'private.check' });
    if (response && typeof response.isPrivate === 'boolean') {
      _isPrivateContext = response.isPrivate;
      return;
    }
  } catch {
    // Background not ready
  }
  try {
    const ext = browser.extension as { inIncognitoContext?: boolean };
    if (typeof ext.inIncognitoContext === 'boolean') {
      _isPrivateContext = ext.inIncognitoContext;
      return;
    }
  } catch {
    // Not available
  }
  _isPrivateContext = false;
}

async function evaluateCurrentUrl(pageSelectors: PackSelectorHit[] = []): Promise<void> {
  const revision = nightRevision;
  try {
    const result = await browser.runtime.sendMessage({
      type: 'content.evaluateUrl',
      url: location.href,
      pageSelectors,
    });
    if (result?.cause === 'night' && typeof result.headline === 'string') {
      if (revision === nightRevision) showNightCover(result.headline);
      return;
    }
    if (result && !result.shouldBlock && revision === nightRevision) clearNightCover();
    await maybeRedirect(result);
  } catch {
    /* background asleep */
  }
}

async function reportDetectedFrontend(): Promise<void> {
  if (window !== window.top) return;
  const match = detectAlternativeFrontend(document, location.href);
  if (!match) return;
  const origin = location.origin;
  if (reportedOrigins.has(origin)) return;
  reportedOrigins.add(origin);
  try {
    const result = await browser.runtime.sendMessage({
      type: 'content.frontendDetected',
      url: location.href,
      host: location.hostname,
      serviceId: match.serviceId,
      frontend: match.frontend,
    });
    await maybeRedirect(result);
  } catch {
    /* background asleep */
  }
}

const CURTAIN_ID = '__lockin_opaque_curtain__';

function coverPageBeforeRedirect(): () => void {
  const root = document.documentElement;
  if (!root) return () => {};
  const body = document.body;
  const visibility = body?.style.visibility;
  const priority = body?.style.getPropertyPriority('visibility');
  const inert = body?.inert;
  if (body) body.inert = true;
  body?.style.setProperty('visibility', 'hidden', 'important');
  for (const media of document.querySelectorAll<HTMLMediaElement>('audio,video')) {
    if (!media.paused) media.pause();
  }
  if (document.getElementById(CURTAIN_ID)) return () => {};
  const curtain = document.createElement('div');
  curtain.id = CURTAIN_ID;
  curtain.setAttribute('aria-hidden', 'true');
  curtain.style.cssText =
    'position:fixed!important;inset:0!important;width:100vw!important;height:100vh!important;' +
    'background:#111214!important;opacity:1!important;z-index:2147483647!important;' +
    'pointer-events:all!important;margin:0!important;padding:0!important;';
  root.appendChild(curtain);
  return () => {
    curtain.remove();
    if (body && !inert) body.inert = false;
    if (body?.style.visibility === 'hidden')
      body.style.setProperty('visibility', visibility ?? '', priority);
  };
}

async function maybeRedirect(result: unknown): Promise<void> {
  if (!result || typeof result !== 'object' || !('shouldBlock' in result) || !result.shouldBlock)
    return;
  if ('cause' in result && result.cause === 'night') return;
  const redirectUrl =
    'redirectUrl' in result && typeof result.redirectUrl === 'string' ? result.redirectUrl : '';
  if (!contentMayNavigateTo(redirectUrl)) return;
  coverPageBeforeRedirect();
  location.replace(redirectUrl);
}

async function fetchAndApplyPageActions(): Promise<void> {
  try {
    const response = await browser.runtime.sendMessage({
      type: 'pageActions.get',
      origin: location.origin,
    });
    if (!response) return;
    if (Array.isArray(response.packs)) {
      const parsedPacks: WebAppPack[] = [];
      for (const raw of response.packs) {
        try {
          parsedPacks.push(fromJson(WebAppPackSchema, raw as JsonValue));
        } catch {
          /* skip malformed pack */
        }
      }
      activeWebPacks = parsedPacks;
    }
    const parsedActions: PageAction[] = [];
    if (Array.isArray(response.actions)) {
      for (const raw of response.actions) {
        try {
          parsedActions.push(fromJson(PageActionSchema, raw as JsonValue));
        } catch {
          /* skip malformed action */
        }
      }
    }
    activeActions = parsedActions;
    await applyPageActions(activeActions);
  } catch {
    /* background asleep */
  }
}

async function applyPageActions(actions: PageAction[]): Promise<void> {
  if (document.readyState === 'loading') {
    await new Promise<void>((resolve) => {
      document.addEventListener('DOMContentLoaded', () => resolve(), { once: true });
    });
  }

  const activeIds = new Set<string>();
  const path = location.pathname;

  for (const action of actions) {
    let supported = false;
    let error: string | undefined;

    if (action.action.case === 'hide') {
      const hide = action.action.value;
      if (!pathMatchesAnyPrefix(path, hide.pathPrefixes)) {
        continue;
      }
      activeIds.add(action.id);
      if (hide.ancestorSelector && hide.matchText.length > 0) {
        applyTextAncestorHide(action.id, hide, document, path);
        supported = true;
      } else {
        supported = applyPersistentHide(action.id, hide.selector);
        if (supported) {
          try {
            for (const el of document.querySelectorAll(hide.selector)) {
              (el as HTMLElement).style.setProperty('display', 'none', 'important');
            }
          } catch {
            supported = false;
            error = 'dangerous or empty selector';
          }
        } else {
          error = 'dangerous or empty selector';
        }
      }
    } else if (action.action.case === 'remove') {
      const selector = action.action.value.selector;
      if (!isSafeCssSelector(selector)) {
        error = 'dangerous or empty selector';
      } else {
        try {
          const elements = document.querySelectorAll(selector);
          if (elements.length === 0) {
            error = 'selector not found';
          } else {
            for (const el of elements) el.remove();
            supported = true;
          }
        } catch {
          error = 'dangerous or empty selector';
        }
      }
    } else if (action.action.case === 'filterCards') {
      activeIds.add(action.id);
      applyFilterCards(action.id, action.action.value, document, path);
      supported = true;
    } else if (action.action.case === 'control') {
      activeIds.add(action.id);
      applyWebControl(action.id, action.action.value, document, location);
      supported = true;
    } else {
      error = 'unknown action type';
    }

    void browser.runtime.sendMessage({
      type: 'pageActions.status',
      actionId: action.id,
      supported,
      error,
    });
  }

  clearStalePersistentHides(activeIds);
  clearStaleWebPackEffects(document, activeIds);
}

function applyDynamicActions(): void {
  const path = location.pathname;
  for (const action of activeActions) {
    if (action.action.case === 'hide') {
      const hide = action.action.value;
      if (hide.ancestorSelector && hide.matchText.length > 0) {
        applyTextAncestorHide(action.id, hide, document, path);
      }
    } else if (action.action.case === 'filterCards') {
      applyFilterCards(action.id, action.action.value, document, path);
    } else if (action.action.case === 'control') {
      applyWebControl(action.id, action.action.value, document, location);
    }
  }
}

function reportCallSignals(periodic: boolean): void {
  if (window !== window.top || activeWebPacks.length === 0) return;
  const now = Date.now();
  const hits = probeCallSignals(activeWebPacks, document, location.hostname);
  for (const hit of hits) {
    const key = `${hit.extensionId}|${hit.signalPrefix}`;
    const prev = activeCallKeys.get(key);
    if (hit.active) {
      const elapsedMs = prev ? Math.min(60_000, Math.max(0, now - prev.lastReportedAt)) : 0;
      if (!prev || periodic || prev.target !== hit.target) {
        activeCallKeys.set(key, { lastReportedAt: now, target: hit.target });
        void browser.runtime.sendMessage({
          type: 'appSignal.report',
          extensionId: hit.extensionId,
          signalPrefix: hit.signalPrefix,
          active: true,
          target: hit.target,
          elapsedMs,
        });
      }
    } else if (prev) {
      const elapsedMs = Math.min(60_000, Math.max(0, now - prev.lastReportedAt));
      activeCallKeys.delete(key);
      void browser.runtime.sendMessage({
        type: 'appSignal.report',
        extensionId: hit.extensionId,
        signalPrefix: hit.signalPrefix,
        active: false,
        target: '',
        elapsedMs,
      });
    }
  }
}

function reportUsage(): void {
  if (_isPrivateContext) return;
  const host = location.hostname.replace(/\.$/, '').toLowerCase();
  if (!host) return;
  void browser.runtime.sendMessage({
    type: 'usage.report',
    hostName: host,
    path: location.pathname,
    foregroundMs: document.visibilityState === 'visible' ? USAGE_TICK_MS : 0,
  });
}
