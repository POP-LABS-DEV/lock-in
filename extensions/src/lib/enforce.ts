import type { ServiceHostGroup, WebAppPack } from '../gen/lockin/browser/v1/wire_pb';
import type { Flow } from '../gen/lockin/policy/v1/flow_pb';
import type { Verdict } from '../gen/lockin/policy/v1/verdict_pb';
import { decidePage, type PageDecision } from './policy';
import type { PackSelectorHit } from './web-packs';
import { type PageView, viewFromVerdict } from './wire';

const FAIL_CLOSED: PageView = {
  shouldBlock: true,
  flowId: '',
  headline: 'Lock-In blocked this page.',
  detail: 'Lock-In can’t complete a required site or page check right now.',
};

export function isFailClosedView(view: PageView): boolean {
  return (
    view.shouldBlock &&
    view.flowId === '' &&
    view.headline === FAIL_CLOSED.headline &&
    view.detail === FAIL_CLOSED.detail
  );
}

export async function resolvePage(
  flows: Flow[],
  url: string,
  connected: boolean,
  ask: (url: string) => Promise<Verdict | null>,
  serviceHosts: ServiceHostGroup[] = [],
  webAppPacks: WebAppPack[] = [],
  extraSelectors: PackSelectorHit[] = [],
  waitForConnection?: () => Promise<boolean>,
): Promise<PageView> {
  const cachedDecision = decidePage(flows, url, serviceHosts, webAppPacks, extraSelectors);
  const needsHost = cachedDecision.kind === 'ask' && cachedDecision.failClosed;

  let hostReady = connected;
  if (!hostReady && needsHost && waitForConnection) {
    hostReady = await waitForConnection();
  }

  // Online, the host core is authoritative for every browser navigation.
  if (hostReady) {
    const verdict = await ask(url);
    if (verdict) {
      // The core already checked the list and the gate. Fail closed only when it does not answer.
      return viewFromVerdict(verdict, webAppPacks);
    }
    // If a fail-closed check dropped during startup/reconnect, wait once and retry.
    if (needsHost && waitForConnection && (await waitForConnection())) {
      const retried = await ask(url);
      if (retried) return viewFromVerdict(retried, webAppPacks);
    }
  }

  // Offline, fall back only to the last accepted, host-scoped policy projection.
  const decision = cachedDecision;
  if (decision.kind === 'allow') return allowView();
  if (decision.kind === 'block') return viewFromDecision(decision);
  return decision.failClosed ? FAIL_CLOSED : allowView();
}

function viewFromDecision(decision: Extract<PageDecision, { kind: 'block' }>): PageView {
  return {
    shouldBlock: true,
    flowId: decision.flowId,
    headline: decision.headline,
    detail: decision.detail,
    ...(decision.redirectUrl ? { redirectUrl: decision.redirectUrl } : {}),
  };
}

function allowView(): PageView {
  return { shouldBlock: false, flowId: '', headline: '', detail: '' };
}
