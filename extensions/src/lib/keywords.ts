import type { Flow } from '../gen/lockin/policy/v1/flow_pb';
import type { PageDecision } from './policy';

const KEYWORD = 'lockin.builtin.keyword';
const KEYWORD_KIND = 'keyword';

/** Window size for local scans; also the legacy tab's one-sample limit. */
export const KEYWORD_TEXT_CAP = 50_000;

/** Saved when a rule had no target yet. The block page uses the rule sentence instead. */
const PLACEHOLDER_HEADLINE = 'Pick an app for this rule.';

/** Action ids stored as explanation detail. They are not a sentence for the block page. */
const ACTION_DETAILS = new Set([
  'close',
  'launch',
  'suspend',
  'notify',
  'hide',
  'redirect',
  'block',
]);

/** Below this length a query or hash value is still read, even if it looks random. */
const OPAQUE_MIN_LENGTH = 24;

/** An unbroken letter/digit/_ run this long marks a sign-in code or session id. */
const OPAQUE_RUN = 16;

/** Digit share that marks a uuid or other id when the long run is broken by hyphens. */
const OPAQUE_DIGIT_SHARE = 0.2;

export function keywordHaystack(url: string, title = '', bodyText = ''): string {
  const capped =
    bodyText.length > KEYWORD_TEXT_CAP ? bodyText.slice(0, KEYWORD_TEXT_CAP) : bodyText;
  return `${keywordUrlText(url)}\n${title}\n${capped}`;
}

/** Host, path, and human query/hash text. Token-shaped values are left out. */
export function keywordUrlText(raw: string): string {
  let url: URL;
  try {
    url = new URL(raw);
  } catch {
    return raw;
  }
  const parts = [
    ...url.hostname.split('.').filter((label) => label.length > 0),
    ...url.pathname
      .split('/')
      .filter((segment) => segment.length > 0)
      .map(decodePart),
  ];
  for (const [key, value] of url.searchParams) {
    parts.push(decodePart(key));
    // An explicit search is user-entered text even when it looks like an opaque id.
    parts.push(
      ...(/^(q|query|search|search_query|keywords)$/i.test(key) ? [value] : textualValues(value)),
    );
  }
  const hash = url.hash.startsWith('#') ? url.hash.slice(1) : url.hash;
  const route = decodePart(hash);
  parts.push(...(/^\/?search[/?=]/i.test(route) ? [route] : textualValues(route)));
  return parts.join('\n');
}

/** Split `a=b&c=d` and keep keys. A single value is kept unless it is a token. */
function textualValues(value: string): string[] {
  if (!value) return [];
  if (!value.includes('&')) return keepValue(value);
  const kept: string[] = [];
  for (const pair of value.split('&')) {
    const eq = pair.indexOf('=');
    if (eq < 0) {
      kept.push(...keepValue(pair));
      continue;
    }
    const key = pair.slice(0, eq);
    if (key) kept.push(key);
    kept.push(...keepValue(pair.slice(eq + 1)));
  }
  return kept;
}

function keepValue(value: string): string[] {
  if (!value || isOpaqueToken(value)) return [];
  return [value];
}

function isOpaqueToken(value: string): boolean {
  if (value.length < OPAQUE_MIN_LENGTH || /\s/.test(value)) return false;
  let digits = 0;
  let run = 0;
  let longest = 0;
  for (const ch of value) {
    if (isRunChar(ch)) {
      run += 1;
      if (run > longest) longest = run;
    } else {
      run = 0;
    }
    if (ch >= '0' && ch <= '9') digits += 1;
  }
  return longest >= OPAQUE_RUN || digits / value.length >= OPAQUE_DIGIT_SHARE;
}

function isRunChar(ch: string): boolean {
  return (
    (ch >= 'a' && ch <= 'z') || (ch >= 'A' && ch <= 'Z') || (ch >= '0' && ch <= '9') || ch === '_'
  );
}

function decodePart(value: string): string {
  try {
    return decodeURIComponent(value);
  } catch {
    return value;
  }
}

export function keywordMatches(haystack: string, keywordsParam: string): boolean {
  const lower = haystack.toLowerCase();
  return keywordTerms(keywordsParam).some((term) => lower.includes(term));
}

function keywordTerms(raw: string): string[] {
  return [
    ...new Set(
      raw
        .split('|')
        .map((term) => term.trim().toLowerCase())
        .filter(Boolean),
    ),
  ];
}

export function keywordScopeAllows(params: Record<string, string>, browserAppId: string): boolean {
  const scanScope = params.scanScope || 'all_except_exempt';
  switch (scanScope) {
    case 'browsers_only':
      // Running inside the browser extension is enough; hello still names the app.
      return browserAppId.length > 0;
    case 'selected_packages_only':
      return csvHas(params.scanPackages, browserAppId);
    case 'all_except_exempt':
      return !csvHas(params.exemptPackages, browserAppId);
    default:
      return true;
  }
}

export function decideKeyword(flows: Flow[], haystack: string, browserAppId: string): PageDecision {
  const lower = haystack.toLowerCase();
  for (const rule of browserKeywordRules(flows, browserAppId)) {
    if (!rule.terms.some((term) => lower.includes(term))) continue;
    const flow = flows.find((flow) => flow.id === rule.flowId);
    if (flow) return blockDecision(flow);
  }
  return { kind: 'allow' };
}

export interface KeywordRule {
  flowId: string;
  terms: string[];
  smart: boolean;
}

/** Only this minimal projection crosses into the isolated content script. */
export function browserKeywordRules(flows: Flow[], browserAppId: string): KeywordRule[] {
  const rules: KeywordRule[] = [];
  for (const flow of flows) {
    if (!flow.enabled || flow.gate?.kind.case !== undefined || !blockingOk(flow)) continue;
    for (const ref of flow.selects) {
      if (
        ref.extensionId !== KEYWORD ||
        ref.kind !== KEYWORD_KIND ||
        !keywordScopeAllows(ref.params, browserAppId)
      )
        continue;
      const terms = keywordTerms(ref.params.keywords ?? '');
      if (terms.length)
        rules.push({
          flowId: flow.id,
          terms,
          smart: ref.params.browserEnforcement === 'smart_filter',
        });
    }
  }
  return rules.sort((a, b) => Number(a.smart) - Number(b.smart));
}

function blockingOk(flow: Flow): boolean {
  const steps = flow.respond?.steps ?? [];
  if (steps.length === 0) return true;
  const step = [...steps]
    .reverse()
    .find((item) => item.fromAttempt <= 1 && item.gate?.kind.case === undefined);
  return step?.action.case === 'block';
}

export function blockDecision(flow: Flow): Extract<PageDecision, { kind: 'block' }> {
  const steps = flow.respond?.steps ?? [];
  const step = [...steps]
    .reverse()
    .find((item) => item.fromAttempt <= 1 && item.gate?.kind.case === undefined);
  const stepCopy = step?.action.case === 'block' ? step.explanation : undefined;
  const chosenHeadline = stepCopy?.headline || flow.explanation?.headline || '';
  const chosenDetail = stepCopy?.detail || flow.explanation?.detail || '';
  const headline =
    !chosenHeadline || chosenHeadline === PLACEHOLDER_HEADLINE
      ? flow.summary || flow.title || 'Lock-In blocked this page.'
      : chosenHeadline;
  const detail = ACTION_DETAILS.has(chosenDetail.trim().toLowerCase()) ? '' : chosenDetail;
  return {
    kind: 'block',
    flowId: flow.id,
    headline,
    detail,
  };
}

function csvHas(csv: string | undefined, value: string): boolean {
  if (!value || !csv) return false;
  return csv.split(',').some((entry) => entry.trim() === value);
}
