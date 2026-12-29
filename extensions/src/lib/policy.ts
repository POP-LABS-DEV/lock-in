import type { ServiceHostGroup, WebAppPack } from '../gen/lockin/browser/v1/wire_pb';
import type { SelectorRef } from '../gen/lockin/extension/v1/selector_pb';
import { type Flow, SelectMode } from '../gen/lockin/policy/v1/flow_pb';
import type { ResponseStep } from '../gen/lockin/policy/v1/response_pb';
import { isAuthNavigationExempt } from './auth';
import { isPairingUrl } from './connection';
import { matchPackUrl, type PackSelectorHit, resolvePackRedirectUrl } from './web-packs';

const WEB = 'lockin.builtin.web';
const HOST = 'host';
const LIST_EXT_PREFIX = 'lock-in.extension.list.';

export type PageDecision =
  | { kind: 'allow' }
  | { kind: 'block'; flowId: string; headline: string; detail: string; redirectUrl?: string }
  | { kind: 'ask'; failClosed: boolean };

export type DnrBlock = { host: string; flowId: string; headline: string };

export function isSameOrSubdomain(domain: string, parent: string): boolean {
  if (domain.toLowerCase() === parent.toLowerCase()) return true;
  const dot = domain.length - parent.length - 1;
  if (dot < 0) return false;
  return (
    domain.charCodeAt(dot) === 46 && domain.slice(dot + 1).toLowerCase() === parent.toLowerCase()
  );
}

export function decidePage(
  flows: Flow[],
  url: string,
  serviceHosts: ServiceHostGroup[] = [],
  webAppPacks: WebAppPack[] = [],
  extraSelectors: PackSelectorHit[] = [],
): PageDecision {
  if (isPairingUrl(url)) return { kind: 'allow' };
  const page = pageTarget(url);
  if (!page) return { kind: 'allow' };
  if (isAuthNavigationExempt(page.host, page.path)) return { kind: 'allow' };

  const packHits = mergePackHits(matchPackUrl(webAppPacks, page.host, page.path), extraSelectors);

  let block: PageDecision | null = null;
  let ask = false;
  let failClosed = false;
  for (const flow of flows) {
    if (!blockingStep(flow)) continue;
    const remote = hasRemoteList(flow);
    const matched = hostMatched(flow, page.host, page.path, serviceHosts, packHits);
    if (!matched && !remote) continue;
    if (!matched) {
      ask = true;
      if (!gateSet(flow)) failClosed = true;
      continue;
    }
    if (gateSet(flow)) {
      ask = true;
      continue;
    }
    if (!block) block = blockDecision(flow, webAppPacks);
  }
  if (block && block.kind === 'block') return block;
  if (ask || failClosed) return { kind: 'ask', failClosed };
  return { kind: 'allow' };
}

export function dnrBlocks(flows: Flow[], serviceHosts: ServiceHostGroup[] = []): DnrBlock[] {
  const blocks: DnrBlock[] = [];
  const seen = new Set<string>();
  const aliases: DnrBlock[] = [];
  for (const flow of flows) {
    if (!blockingStep(flow) || gateSet(flow)) continue;
    if (flow.selectMode === SelectMode.ALL_EXCEPT_LISTED) continue;
    if (webHosts(flow.exceptions).length > 0) continue;
    for (const ref of webHosts(flow.selects)) {
      if (allowPaths(ref).length > 0) continue;
      if (splitHostAndPath(ref).path) continue;
      if (redirectTargetUrl(flow)) continue;
      const host = normalizeKey(splitHostAndPath(ref).host);
      if (!host) continue;
      const headline = copyOf(flow).headline;
      if (!seen.has(host)) {
        seen.add(host);
        blocks.push({ host, flowId: flow.id, headline });
      }
      for (const sibling of expandServiceDnrHosts(host, serviceHosts)) {
        if (!seen.has(sibling)) {
          seen.add(sibling);
          aliases.push({ host: sibling, flowId: flow.id, headline });
        }
      }
    }
  }
  blocks.sort((left, right) => left.host.localeCompare(right.host));
  aliases.sort((left, right) => left.host.localeCompare(right.host));
  return [...blocks, ...aliases];
}

function pageTarget(url: string): { host: string; path: string } | null {
  let parsed: URL;
  try {
    parsed = new URL(url);
  } catch {
    return null;
  }
  if (parsed.protocol !== 'http:' && parsed.protocol !== 'https:') return null;
  const host = parsed.hostname.replace(/\.$/, '').toLowerCase();
  if (!host) return null;
  return { host, path: parsed.pathname || '/' };
}

function hostMatched(
  flow: Flow,
  host: string,
  path: string,
  serviceHosts: ServiceHostGroup[],
  packHits: PackSelectorHit[],
): boolean {
  if (webHosts(flow.exceptions).some((ref) => exceptionHits(ref, host, path))) return false;
  if (packHits.length > 0 && socialSelectorHit(flow.exceptions, packHits)) return false;

  if (flow.selectMode === SelectMode.ALL_EXCEPT_LISTED) {
    if (packHits.length > 0) {
      const socialAllowlistMatch = packHits.some(
        (hit) =>
          flow.selects.some(
            (ref) => ref.extensionId === hit.extensionId && ref.kind === hit.kind,
          ) && !socialSelectorHit(flow.selects, [hit]),
      );
      if (socialAllowlistMatch) return true;
    }
    if (flow.selects.length === 0) return true;
    const listed = webHosts(flow.selects);
    if (listed.length === 0) return false;
    return !listed.some((ref) => hostKeyMatches(host, ref.key));
  }

  if (packHits.length > 0 && socialSelectorHit(flow.selects, packHits)) return true;
  const selects = webHosts(flow.selects);
  if (selects.some((ref) => selectHits(ref, host, path))) return true;
  if (serviceHosts.length === 0) return false;
  return serviceAliasMatches(selects, host, serviceHosts);
}

function mergePackHits(base: PackSelectorHit[], extras: PackSelectorHit[]): PackSelectorHit[] {
  if (extras.length === 0) return base;
  const merged = [...base];
  for (const extra of extras) {
    if (!extra.extensionId || !extra.kind || !extra.key) continue;
    if (extra.key !== '__unknown__') {
      for (let i = merged.length - 1; i >= 0; i -= 1) {
        const cur = merged[i];
        if (
          cur &&
          cur.extensionId === extra.extensionId &&
          cur.kind === extra.kind &&
          cur.key === '__unknown__'
        ) {
          merged.splice(i, 1);
        }
      }
    }
    const exists = merged.some(
      (h) =>
        h.extensionId === extra.extensionId &&
        h.kind === extra.kind &&
        h.key.toLowerCase() === extra.key.toLowerCase(),
    );
    if (!exists) merged.push(extra);
  }
  return merged;
}

function isWholeHostSelector(selector: SelectorRef): boolean {
  const parsed = splitHostAndPath(selector);
  return !parsed.path && allowPaths(selector).length === 0;
}

function serviceAliasMatches(
  selects: SelectorRef[],
  host: string,
  serviceHosts: ServiceHostGroup[],
): boolean {
  const wholeHostKeys = selects
    .filter(isWholeHostSelector)
    .map((ref) => normalizeKey(splitHostAndPath(ref).host))
    .filter((key) => key.length > 0);
  if (wholeHostKeys.length === 0) return false;
  for (const group of serviceHosts) {
    const hostMatchesGroup =
      group.aliasHosts.some((alias) => hostKeyMatches(host, alias)) ||
      group.canonicalHosts.some((canonical) => hostKeyMatches(host, canonical));
    if (!hostMatchesGroup) continue;
    const flowTargetsService = wholeHostKeys.some((wantedKey) =>
      group.canonicalHosts.some(
        (canonical) => hostKeyMatches(canonical, wantedKey) || hostKeyMatches(wantedKey, canonical),
      ),
    );
    if (flowTargetsService) return true;
  }
  return false;
}

function expandServiceDnrHosts(canonicalHost: string, serviceHosts: ServiceHostGroup[]): string[] {
  const out: string[] = [];
  for (const group of serviceHosts) {
    const matchesGroup = group.canonicalHosts.some(
      (canonical) =>
        hostKeyMatches(canonical, canonicalHost) || hostKeyMatches(canonicalHost, canonical),
    );
    if (!matchesGroup) continue;
    for (const candidate of [...group.canonicalHosts, ...group.aliasHosts]) {
      const normalized = normalizeKey(candidate);
      if (normalized && normalized !== canonicalHost) {
        out.push(normalized);
      }
    }
  }
  return out;
}

function socialSelectorHit(refs: SelectorRef[], hits: PackSelectorHit[]): boolean {
  for (const ref of refs) {
    const wanted = ref.key.trim().replace(/^@+/, '').toLowerCase();
    if (!wanted || !ref.extensionId) continue;
    for (const hit of hits) {
      if (
        hit.extensionId === ref.extensionId &&
        hit.kind === ref.kind &&
        hit.key.trim().replace(/^@+/, '').toLowerCase() === wanted
      ) {
        return true;
      }
    }
  }
  return false;
}

function webHosts(refs: SelectorRef[]): SelectorRef[] {
  return refs.filter(
    (ref) => ref.extensionId === WEB && ref.kind === HOST && ref.key.trim().length > 0,
  );
}

function hasRemoteList(flow: Flow): boolean {
  return flow.selects.some(
    (ref) =>
      (ref.extensionId === WEB && (ref.kind === 'list' || ref.kind === 'category')) ||
      ref.extensionId.startsWith(LIST_EXT_PREFIX),
  );
}

function gateSet(flow: Flow): boolean {
  return flow.gate?.kind.case !== undefined || flow.profileId.trim().length > 0;
}

function blockingStep(flow: Flow): ResponseStep | 'implicit' | null {
  if (!flow.enabled) return null;
  const steps = flow.respond?.steps ?? [];
  if (steps.length === 0) return 'implicit';
  const step = [...steps]
    .reverse()
    .find((item) => item.fromAttempt <= 1 && item.gate?.kind.case === undefined);
  if (step?.action.case === 'block' || step?.action.case === 'redirect') return step;
  return null;
}

function blockDecision(flow: Flow, webAppPacks: WebAppPack[] = []): PageDecision {
  const copy = copyOf(flow);
  const redirectUrl = redirectTargetUrl(flow, webAppPacks);
  return {
    kind: 'block',
    flowId: flow.id,
    headline: copy.headline,
    detail: copy.detail,
    ...(redirectUrl ? { redirectUrl } : {}),
  };
}

export function resolveRedirectUrl(
  target?: SelectorRef,
  webAppPacks: WebAppPack[] = [],
  flow?: Flow,
): string | undefined {
  return resolvePackRedirectUrl(webAppPacks, target, flow);
}

function redirectTargetUrl(flow: Flow, webAppPacks: WebAppPack[] = []): string | undefined {
  const step = blockingStep(flow);
  if (!step || step === 'implicit' || step.action.case !== 'redirect') return undefined;
  return resolveRedirectUrl(step.action.value.target, webAppPacks, flow);
}

function splitHostAndPath(selector: SelectorRef): { host: string; path: string | undefined } {
  const trimmed = selector.key.trim();
  const slash = trimmed.indexOf('/');
  const host = slash >= 0 ? trimmed.slice(0, slash) : trimmed;
  const inlinePath = slash >= 0 ? trimmed.slice(slash) : undefined;
  const paramPath = selector.params?.path?.trim();
  return {
    host,
    path: paramPath && paramPath.length > 0 ? paramPath : inlinePath,
  };
}

function copyOf(flow: Flow): { headline: string; detail: string } {
  const step = blockingStep(flow);
  const stepCopy = step && step !== 'implicit' ? step.explanation : undefined;
  return {
    headline:
      stepCopy?.headline ||
      flow.explanation?.headline ||
      flow.title ||
      'Lock-In blocked this page.',
    detail: stepCopy?.detail || flow.explanation?.detail || '',
  };
}

function hostKeyMatches(host: string, key: string): boolean {
  const parent = normalizeKey(key);
  if (!parent) return false;
  return isSameOrSubdomain(host, parent);
}

function normalizeKey(key: string): string {
  return key.trim().replace(/\.$/, '').toLowerCase();
}

function allowPaths(selector: SelectorRef): string[] {
  return (selector.params.allow_paths ?? '')
    .split(',')
    .map((prefix) => prefix.trim())
    .filter((prefix) => prefix.length > 0);
}

function selectHits(selector: SelectorRef, host: string, path: string): boolean {
  const parsed = splitHostAndPath(selector);
  if (!hostKeyMatches(host, parsed.host)) return false;
  if (parsed.path && !pathMatchesPrefix(path, parsed.path)) return false;
  return !pathListed(selector, path);
}

function exceptionHits(selector: SelectorRef, host: string, path: string): boolean {
  const parsed = splitHostAndPath(selector);
  if (!hostKeyMatches(host, parsed.host)) return false;
  if (parsed.path && !pathMatchesPrefix(path, parsed.path)) return false;
  const prefixes = allowPaths(selector);
  if (prefixes.length === 0) return true;
  return pathListed(selector, path);
}

function pathListed(selector: SelectorRef, path: string): boolean {
  return allowPaths(selector).some((prefix) => pathMatchesPrefix(path, prefix));
}

function pathMatchesPrefix(path: string, prefix: string): boolean {
  const normalized = path.startsWith('/') ? path : `/${path}`;
  const wanted = prefix.startsWith('/') ? prefix : `/${prefix}`;
  const wantedClean = wanted.replace(/\/+$/, '') || '/';
  return normalized === wantedClean || normalized.startsWith(`${wantedClean}/`);
}
