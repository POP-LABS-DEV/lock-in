import { create } from '@bufbuild/protobuf';
import type {
  ApplyControl,
  FilterCards,
  HideElement,
  WebAppPack,
} from '../gen/lockin/browser/v1/wire_pb';
import { WebAppPackSchema, WebSurfaceRuleSchema } from '../gen/lockin/browser/v1/wire_pb';
import { WebControlKind } from '../gen/lockin/builtin/v1/phone_ui_pb';
import type { SelectorRef } from '../gen/lockin/extension/v1/selector_pb';
import { type Flow, SelectMode } from '../gen/lockin/policy/v1/flow_pb';
import { cssEscapeIdent, isSafeCssSelector } from './page-actions';

export { isSafeCssSelector };

const REGEX_CACHE = new Map<string, RegExp>();

function compiledRegex(pattern: string, flags = 'i'): RegExp | null {
  const key = `${flags}\0${pattern}`;
  const cached = REGEX_CACHE.get(key);
  if (cached) return cached;
  try {
    const compiled = new RegExp(pattern, flags);
    REGEX_CACHE.set(key, compiled);
    return compiled;
  } catch {
    return null;
  }
}

export const UNKNOWN_SENTINEL = '__unknown__';

export interface PackSelectorHit {
  extensionId: string;
  kind: string;
  key: string;
}

export interface CallProbeHit {
  extensionId: string;
  signalPrefix: string;
  active: boolean;
  target: string;
}

const LEGACY_INSTAGRAM_PACK: WebAppPack = create(WebAppPackSchema, {
  extensionId: 'lock-in.extension.social.instagram',
  displayName: 'Instagram',
  hosts: ['instagram.com'],
  defaultRedirectSurface: 'direct_inbox',
  surfaces: [
    create(WebSurfaceRuleSchema, {
      key: 'home_feed',
      webPathPrefixes: ['instagram.com/'],
      webCanonicalUrl: 'https://www.instagram.com/',
    }),
    create(WebSurfaceRuleSchema, {
      key: 'reels',
      webPathPrefixes: ['instagram.com/reels', 'instagram.com/reel'],
      webCanonicalUrl: 'https://www.instagram.com/reels/',
    }),
    create(WebSurfaceRuleSchema, {
      key: 'explore',
      webPathPrefixes: ['instagram.com/explore'],
      webCanonicalUrl: 'https://www.instagram.com/explore/',
    }),
    create(WebSurfaceRuleSchema, {
      key: 'stories',
      webPathPrefixes: ['instagram.com/stories'],
      webCanonicalUrl: 'https://www.instagram.com/stories/',
    }),
    create(WebSurfaceRuleSchema, {
      key: 'direct',
      webPathPrefixes: ['instagram.com/direct'],
      webCanonicalUrl: 'https://www.instagram.com/direct/inbox/',
    }),
    create(WebSurfaceRuleSchema, {
      key: 'direct_inbox',
      webPathPrefixes: ['instagram.com/direct/inbox'],
      webCanonicalUrl: 'https://www.instagram.com/direct/inbox/',
    }),
    create(WebSurfaceRuleSchema, {
      key: 'direct_requests',
      webPathPrefixes: ['instagram.com/direct/requests'],
      webCanonicalUrl: 'https://www.instagram.com/direct/requests/',
    }),
    create(WebSurfaceRuleSchema, {
      key: 'direct_thread',
      webPathPrefixes: ['instagram.com/direct/t'],
      webCanonicalUrl: 'https://www.instagram.com/direct/inbox/',
    }),
    create(WebSurfaceRuleSchema, {
      key: 'profile',
      webPathPrefixes: [],
      webCanonicalUrl: 'https://www.instagram.com/accounts/edit/',
    }),
  ],
});

const IG_RESERVED_PATHS = new Set([
  '',
  'reels',
  'reel',
  'explore',
  'direct',
  'stories',
  'accounts',
  'p',
  'tv',
  'create',
  'about',
  'legal',
  'developer',
  'directory',
]);

export function hostMatches(host: string, parent: string): boolean {
  const h = host
    .trim()
    .replace(/\.$/, '')
    .replace(/^www\./i, '')
    .toLowerCase();
  const p = parent
    .trim()
    .replace(/\.$/, '')
    .replace(/^www\./i, '')
    .toLowerCase();
  if (!h || !p) return false;
  return h === p || h.endsWith(`.${p}`);
}

export function pathMatchesWebPrefix(host: string, path: string, rawPrefix: string): boolean {
  const cleaned = rawPrefix.trim().replace(/^https?:\/\//i, '');
  const slash = cleaned.indexOf('/');
  const wantHost = slash >= 0 ? cleaned.slice(0, slash) : cleaned;
  const wantPath = slash >= 0 ? cleaned.slice(slash) : '';
  if (wantHost && !hostMatches(host, wantHost)) return false;

  const normPath = (path || '/').replace(/\/+$/, '').toLowerCase() || '/';
  if (!wantPath || wantPath === '/') {
    // Explicit trailing slash "host/" matches ONLY the root path "/" so home_feed doesn't match every subpath.
    return slash >= 0 ? normPath === '/' : true;
  }
  const normWant = wantPath.replace(/\/+$/, '').toLowerCase();
  return normPath === normWant || normPath.startsWith(`${normWant}/`);
}

export function pathMatchesAnyPrefix(path: string, prefixes: string[]): boolean {
  if (prefixes.length === 0) return true;
  const normPath = (path || '/').replace(/\/+$/, '').toLowerCase() || '/';
  return prefixes.some((raw) => {
    const cleaned = raw.trim().replace(/\/+$/, '').toLowerCase() || '/';
    if (cleaned === '/') return normPath === '/';
    return normPath === cleaned || normPath.startsWith(`${cleaned}/`);
  });
}

function effectivePacks(packs: WebAppPack[]): WebAppPack[] {
  return packs.length > 0 ? packs : [LEGACY_INSTAGRAM_PACK];
}

function pushHit(hits: PackSelectorHit[], extensionId: string, kind: string, key: string): void {
  const trimmed = key.trim();
  if (!trimmed) return;
  if (
    hits.some(
      (h) =>
        h.extensionId === extensionId &&
        h.kind === kind &&
        h.key.toLowerCase() === trimmed.toLowerCase(),
    )
  ) {
    return;
  }
  hits.push({ extensionId, kind, key: trimmed });
}

function normalizeEntity(raw: string, stripPrefix: string): string {
  let value = raw.trim();
  if (stripPrefix && value.startsWith(stripPrefix)) {
    value = value.slice(stripPrefix.length);
  }
  return value.trim();
}

function evaluateUrlEntityRules(
  pack: WebAppPack,
  host: string,
  path: string,
  matchedSurfaces: string[],
  hits: PackSelectorHit[],
): void {
  for (const rule of pack.entityRules) {
    if (!rule.selectorKind || !rule.urlPathRegex) continue;
    if (rule.hosts.length > 0 && !rule.hosts.some((h) => hostMatches(host, h))) continue;
    if (
      rule.requiredSurfaceKeys.length > 0 &&
      !rule.requiredSurfaceKeys.some((k) => matchedSurfaces.includes(k))
    ) {
      continue;
    }
    try {
      const re = compiledRegex(rule.urlPathRegex);
      if (!re) continue;
      const m = re.exec(path);
      const groupIdx = rule.captureGroup > 0 ? rule.captureGroup : 1;
      const raw = m?.[groupIdx] ?? m?.[1] ?? '';
      const val = normalizeEntity(raw, rule.stripPrefix);
      if (val && !rule.ignoreValues.some((ign) => ign.toLowerCase() === val.toLowerCase())) {
        pushHit(hits, pack.extensionId, rule.selectorKind, val);
      }
    } catch {
      /* invalid regex ignored */
    }
  }
}

function legacyInstagramCompatHits(host: string, path: string, hits: PackSelectorHit[]): void {
  if (!hostMatches(host, 'instagram.com')) return;
  const segs = path
    .replace(/^\/+|\/+$/g, '')
    .split('/')
    .filter((s) => s.length > 0);
  const ext = 'lock-in.extension.social.instagram';
  const head = segs[0]?.toLowerCase() ?? '';
  if (!head) {
    pushHit(hits, ext, 'surface', 'home_feed');
    pushHit(hits, ext, 'surface', 'non_dm');
    return;
  }
  if (head === 'reels' || head === 'reel' || head === 'explore') {
    pushHit(hits, ext, 'surface', 'non_dm');
  } else if (head === 'stories') {
    pushHit(hits, ext, 'surface', 'non_dm');
    const author = segs[1]?.replace(/^@+/, '');
    if (author && author.toLowerCase() !== 'highlights') {
      pushHit(hits, ext, 'story_author', author);
    }
  } else if (head === 'direct') {
    const sub = segs[1]?.toLowerCase() ?? '';
    if (sub === '') pushHit(hits, ext, 'surface', 'direct_inbox');
  } else if (!IG_RESERVED_PATHS.has(head)) {
    const handle = (segs[0] ?? '').replace(/^@+/, '');
    if (handle) {
      pushHit(hits, ext, 'surface', 'profile');
      pushHit(hits, ext, 'surface', 'other_profile');
      pushHit(hits, ext, 'surface', 'non_dm');
      pushHit(hits, ext, 'profile', handle);
    }
  }
}

/**
 * Evaluates all `WebAppPack` URL surface rules and URL-regex entity rules against `(host, path)`.
 * Emits `surface:__unknown__` when `host` belongs to a pack but zero surfaces matched so
 * allowlists (`SelectMode.ALL_EXCEPT_LISTED`) fail closed.
 */
export function matchPackUrl(packs: WebAppPack[], host: string, path: string): PackSelectorHit[] {
  const activePacks = effectivePacks(packs);
  const hits: PackSelectorHit[] = [];

  for (const pack of activePacks) {
    const inHost = pack.hosts.some((h) => hostMatches(host, h));
    const matchedSurfaces: string[] = [];
    for (const surface of pack.surfaces) {
      if (
        surface.webPathPrefixes.length > 0 &&
        surface.webPathPrefixes.some((p) => pathMatchesWebPrefix(host, path, p))
      ) {
        matchedSurfaces.push(surface.key);
        pushHit(hits, pack.extensionId, 'surface', surface.key);
      }
    }
    if (!inHost && matchedSurfaces.length === 0) continue;

    if (pack.entityRules.length > 0) {
      evaluateUrlEntityRules(pack, host, path, matchedSurfaces, hits);
    } else if (pack.extensionId === 'lock-in.extension.social.instagram') {
      legacyInstagramCompatHits(host, path, hits);
    }

    // Re-collect matched surfaces including legacy compat before deciding __unknown__.
    const finalSurfaces = hits
      .filter((h) => h.extensionId === pack.extensionId && h.kind === 'surface')
      .map((h) => h.key);
    if (inHost && finalSurfaces.length === 0) {
      pushHit(hits, pack.extensionId, 'surface', UNKNOWN_SENTINEL);
    }
  }

  return hits;
}

function readDomValue(el: Element, attr: string): string {
  const mode = attr.trim().toLowerCase();
  if (!mode || mode === 'text' || mode === 'textcontent') {
    return el.textContent?.trim() ?? '';
  }
  return el.getAttribute(attr)?.trim() ?? '';
}

function applyValueRegex(raw: string, regexStr: string): string {
  if (!regexStr) return raw;
  try {
    const re = compiledRegex(regexStr);
    if (!re) return '';
    const m = re.exec(raw);
    if (!m) return '';
    return m[1] ?? m[0] ?? '';
  } catch {
    return '';
  }
}

/**
 * Runs both URL and DOM-based `WebEntityRule` extractors inside a browser tab's content script.
 */
export function extractDomSelectors(
  packs: WebAppPack[],
  doc: Document,
  host: string,
  path: string,
): PackSelectorHit[] {
  const hits = matchPackUrl(packs, host, path);
  const activePacks = effectivePacks(packs);

  for (const pack of activePacks) {
    if (!pack.hosts.some((h) => hostMatches(host, h))) continue;
    const matchedSurfaces = hits
      .filter((h) => h.extensionId === pack.extensionId && h.kind === 'surface')
      .map((h) => h.key);

    for (const rule of pack.entityRules) {
      if (!rule.selectorKind) continue;
      if (rule.hosts.length > 0 && !rule.hosts.some((h) => hostMatches(host, h))) continue;
      if (
        rule.requiredSurfaceKeys.length > 0 &&
        !rule.requiredSurfaceKeys.some((k) => matchedSurfaces.includes(k))
      ) {
        continue;
      }
      const domSelectors = rule.domSelectors.filter(
        (s) => s.trim().length > 0 && !s.includes('||') && isSafeCssSelector(s),
      );
      if (domSelectors.length === 0) continue;

      let extracted = false;
      for (const sel of domSelectors) {
        let el: Element | null = null;
        try {
          el = doc.querySelector(sel);
        } catch {
          continue;
        }
        if (!el) continue;
        const raw = applyValueRegex(readDomValue(el, rule.domAttr), rule.domValueRegex);
        const val = normalizeEntity(raw, rule.stripPrefix);
        if (val && !rule.ignoreValues.some((ign) => ign.toLowerCase() === val.toLowerCase())) {
          pushHit(hits, pack.extensionId, rule.selectorKind, val);
          extracted = true;
        }
      }
      if (
        !extracted &&
        rule.emitUnknownOnSurface &&
        !hits.some((h) => h.extensionId === pack.extensionId && h.kind === rule.selectorKind)
      ) {
        pushHit(hits, pack.extensionId, rule.selectorKind, UNKNOWN_SENTINEL);
      }
    }
  }

  return hits;
}

/**
 * Resolves a redirect target `SelectorRef` (or allowlist flow's default destination) to a canonical
 * web URL using the pack's `webCanonicalUrl` metadata.
 */
export function resolvePackRedirectUrl(
  packs: WebAppPack[],
  target?: SelectorRef,
  flow?: Flow,
): string | undefined {
  if (target) {
    const explicitUrl = target.params?.url?.trim();
    if (explicitUrl && /^https?:\/\//i.test(explicitUrl)) return explicitUrl;
    const key = target.key.trim();
    if (/^https?:\/\//i.test(key)) return key;
    for (const pack of effectivePacks(packs)) {
      if (pack.extensionId !== target.extensionId) continue;
      if (target.kind === 'surface') {
        const surface = pack.surfaces.find((s) => s.key === key);
        if (surface?.webCanonicalUrl) return surface.webCanonicalUrl;
      }
      if (pack.defaultRedirectSurface) {
        const fallback = pack.surfaces.find((s) => s.key === pack.defaultRedirectSurface);
        if (fallback?.webCanonicalUrl) return fallback.webCanonicalUrl;
      }
    }
  }
  if (flow && flow.selectMode === SelectMode.ALL_EXCEPT_LISTED) {
    for (const sel of flow.selects) {
      if (sel.kind !== 'surface') continue;
      for (const pack of effectivePacks(packs)) {
        if (pack.extensionId !== sel.extensionId) continue;
        const surface = pack.surfaces.find((s) => s.key === sel.key);
        if (surface?.webCanonicalUrl) return surface.webCanonicalUrl;
      }
    }
  }
  return undefined;
}

const CARD_HIDE_ATTR = 'data-lockin-card-hidden';

/**
 * Hides elements matched by ancestor selector + case-insensitive text phrases (e.g., inline Reels
 * or Shorts shelves inside feeds).
 */
export function applyTextAncestorHide(
  actionId: string,
  hide: HideElement,
  doc: Document,
  path: string,
): number {
  if (!hide.ancestorSelector || hide.matchText.length === 0) return 0;
  if (!isSafeCssSelector(hide.ancestorSelector)) return 0;
  if (!pathMatchesAnyPrefix(path, hide.pathPrefixes)) return 0;
  const phrases = hide.matchText.map((p) => p.trim().toLowerCase()).filter(Boolean);
  if (phrases.length === 0) return 0;
  let hidden = 0;
  let nodes: NodeListOf<Element>;
  try {
    nodes = doc.querySelectorAll(hide.ancestorSelector);
  } catch {
    return 0;
  }
  for (const node of nodes) {
    const text = (node.textContent ?? '').toLowerCase();
    if (phrases.every((phrase) => text.includes(phrase))) {
      const htmlEl = node as HTMLElement;
      htmlEl.style.setProperty('display', 'none', 'important');
      htmlEl.setAttribute(CARD_HIDE_ATTR, actionId);
      hidden += 1;
    }
  }
  return hidden;
}

/**
 * Filters feed/list/search cards against an allowlist or blocklist of entity keys (e.g., YouTube
 * channel allowlist/blocklist on Home & Search, Discord server/DM rows).
 */
export function applyFilterCards(
  actionId: string,
  filter: FilterCards,
  doc: Document,
  path: string,
): number {
  if (!filter.cardSelector || filter.entitySelectors.length === 0 || filter.keys.length === 0) {
    return 0;
  }
  if (!isSafeCssSelector(filter.cardSelector)) return 0;
  if (filter.entitySelectors.some((sel) => !isSafeCssSelector(sel))) return 0;
  if (!pathMatchesAnyPrefix(path, filter.requiredPathPrefixes)) return 0;

  const wanted = new Set(filter.keys.map((k) => k.trim().toLowerCase()).filter(Boolean));
  let cards: NodeListOf<Element>;
  try {
    cards = doc.querySelectorAll(filter.cardSelector);
  } catch {
    return 0;
  }

  let hidden = 0;
  for (const card of cards) {
    let extracted = '';
    for (const entitySel of filter.entitySelectors) {
      let el: Element | null = null;
      try {
        el = card.querySelector(entitySel);
      } catch {
        continue;
      }
      if (!el) continue;
      const raw = applyValueRegex(readDomValue(el, filter.entityAttr), filter.entityRegex);
      const val = normalizeEntity(raw, filter.stripPrefix).toLowerCase();
      if (val) {
        extracted = val;
        break;
      }
    }

    const matchesList = extracted.length > 0 && wanted.has(extracted);
    const shouldHide = filter.allowlistMode ? !matchesList : matchesList;
    const htmlCard = card as HTMLElement;
    if (shouldHide) {
      htmlCard.style.setProperty('display', 'none', 'important');
      htmlCard.setAttribute(CARD_HIDE_ATTR, actionId);
      hidden += 1;
    } else if (htmlCard.getAttribute(CARD_HIDE_ATTR) === actionId) {
      htmlCard.style.removeProperty('display');
      htmlCard.removeAttribute(CARD_HIDE_ATTR);
    }
  }
  return hidden;
}

const CONTROL_STYLE_ATTR = 'data-lockin-control-id';

function setControlCss(doc: Document, actionId: string, css: string): void {
  const host = doc.head ?? doc.documentElement;
  if (!host) return;
  const escaped = cssEscapeIdent(actionId);
  let style = doc.querySelector(
    `style[${CONTROL_STYLE_ATTR}="${escaped}"]`,
  ) as HTMLStyleElement | null;
  if (!style) {
    style = doc.createElement('style');
    style.setAttribute(CONTROL_STYLE_ATTR, actionId);
    host.appendChild(style);
  }
  style.textContent = css;
}

/**
 * Applies a declarative `WebControlPattern` auto-control (disable autoplay, rewrite `/shorts/` ->
 * `/watch?v=`, audio-only, pause media, hide thumbnails, mute hover previews).
 */
export function applyWebControl(
  actionId: string,
  control: ApplyControl,
  doc: Document,
  loc: Pick<Location, 'pathname' | 'origin' | 'replace'>,
): boolean {
  if (!pathMatchesAnyPrefix(loc.pathname, control.pathPrefixes)) return false;

  switch (control.controlKind) {
    case WebControlKind.REWRITE_URL_PREFIX: {
      const fromPrefix = control.params.from_prefix ?? '/shorts/';
      const toTemplate = control.params.to_template ?? '/watch?v={id}';
      if (!(toTemplate.startsWith('/') && !toTemplate.startsWith('//'))) return false;
      if (loc.pathname.startsWith(fromPrefix)) {
        const rest = loc.pathname.slice(fromPrefix.length).replace(/^\/+|\/+$/g, '');
        const id = rest.split('/')[0];
        if (id) {
          const target = `${loc.origin}${toTemplate.replace('{id}', encodeURIComponent(id))}`;
          loc.replace(target);
          return true;
        }
      }
      return false;
    }
    case WebControlKind.DISABLE_AUTOPLAY: {
      const selector =
        control.params.selector ??
        'button.ytp-autonav-toggle-button[aria-checked="true"], .ytp-autonav-toggle-button[aria-checked="true"]';
      if (!isSafeCssSelector(selector)) return false;
      const btn = doc.querySelector(selector) as HTMLElement | null;
      if (btn) {
        btn.click();
        return true;
      }
      return false;
    }
    case WebControlKind.FORCE_AUDIO_ONLY: {
      const selector = control.params.selector ?? 'video, .html5-video-player video';
      if (!isSafeCssSelector(selector)) return false;
      setControlCss(
        doc,
        actionId,
        `${selector} { opacity: 0 !important; visibility: hidden !important; pointer-events: none !important; }`,
      );
      return true;
    }
    case WebControlKind.PAUSE_MEDIA: {
      let paused = false;
      for (const media of doc.querySelectorAll('video, audio')) {
        const el = media as HTMLMediaElement;
        if (!el.paused) {
          el.pause();
          paused = true;
        }
      }
      return paused;
    }
    case WebControlKind.HIDE_THUMBNAILS: {
      const selector =
        control.params.selector ??
        'ytd-thumbnail, yt-thumbnail-view-model, ytd-playlist-thumbnail, .ytp-videowall-still-image';
      if (!isSafeCssSelector(selector)) return false;
      setControlCss(
        doc,
        actionId,
        `${selector} { visibility: hidden !important; opacity: 0 !important; }`,
      );
      return true;
    }
    case WebControlKind.MUTE_PREVIEWS: {
      const selector =
        control.params.selector ??
        'ytd-video-preview, #video-preview, #mouseover-overlay, #hover-overlays';
      if (!isSafeCssSelector(selector)) return false;
      setControlCss(
        doc,
        actionId,
        `${selector} { display: none !important; pointer-events: none !important; }`,
      );
      return true;
    }
    default:
      return false;
  }
}

/** Clears card/control DOM artifacts whose action IDs are no longer active. */
export function clearStaleWebPackEffects(doc: Document, activeIds: Set<string>): void {
  for (const style of doc.querySelectorAll(`style[${CONTROL_STYLE_ATTR}]`)) {
    const id = style.getAttribute(CONTROL_STYLE_ATTR) ?? '';
    if (!activeIds.has(id)) style.remove();
  }
  for (const el of doc.querySelectorAll(`[${CARD_HIDE_ATTR}]`)) {
    const id = el.getAttribute(CARD_HIDE_ATTR) ?? '';
    if (!activeIds.has(id)) {
      (el as HTMLElement).style.removeProperty('display');
      el.removeAttribute(CARD_HIDE_ATTR);
    }
  }
}

/** Evaluates declarative `CallSignalPattern` DOM probes (e.g., Discord Web active voice bar). */
export function probeCallSignals(packs: WebAppPack[], doc: Document, host: string): CallProbeHit[] {
  const hits: CallProbeHit[] = [];
  for (const pack of packs) {
    for (const pattern of pack.callSignals) {
      const hosts = pattern.webHosts.length > 0 ? pattern.webHosts : pack.hosts;
      if (!hosts.some((h) => hostMatches(host, h))) continue;
      const active = pattern.webActiveSelectors.some((sel) => {
        if (!isSafeCssSelector(sel)) return false;
        try {
          return Boolean(doc.querySelector(sel));
        } catch {
          return false;
        }
      });
      let target = '';
      if (active) {
        for (const sel of pattern.webTargetSelectors) {
          if (!isSafeCssSelector(sel)) continue;
          try {
            const text = doc.querySelector(sel)?.textContent?.trim();
            if (text) {
              target = text;
              break;
            }
          } catch {
            /* ignore invalid selector */
          }
        }
      }
      hits.push({
        extensionId: pack.extensionId,
        signalPrefix: pattern.signalPrefix,
        active,
        target,
      });
    }
  }
  return hits;
}
