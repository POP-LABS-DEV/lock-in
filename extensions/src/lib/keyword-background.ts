import type { PageAction } from '../gen/lockin/browser/v1/wire_pb';
import type { Flow } from '../gen/lockin/policy/v1/flow_pb';
import type { KeywordPolicy } from './keyword-watch';
import { blockDecision, browserKeywordRules } from './keywords';
import { validatePageAction } from './page-actions';
import { pathMatchesAnyPrefix } from './web-packs';
import type { PageView } from './wire';

export async function refreshKeywordTab(tabId: number) {
  await browser.tabs
    .sendMessage(tabId, { type: 'keyword.refresh' }, { frameId: 0 })
    .catch(() => undefined);
}

export function keywordPolicy(
  url: string,
  revision: string,
  flows: Flow[],
  appId: string,
  actions: Iterable<PageAction>,
): KeywordPolicy {
  const { origin, pathname } = new URL(url);
  const packCards: string[] = [];
  for (const action of actions) {
    if (
      action.origin !== origin ||
      action.action.case !== 'filterCards' ||
      !validatePageAction(action).valid
    )
      continue;
    const filter = action.action.value;
    if (pathMatchesAnyPrefix(pathname, filter.requiredPathPrefixes))
      packCards.push(filter.cardSelector);
  }
  return { revision, rules: browserKeywordRules(flows, appId), packCards };
}

/** Only one pending body check per tab. A navigation or a stronger redirect
 * invalidates it even before tabs.get starts showing the new address. */
export class KeywordChecks {
  private readonly pending = new Map<number, string>();

  invalidate(tabId: number) {
    this.pending.delete(tabId);
  }

  async confirm(
    tabId: number,
    url: string,
    check: string,
    flow: Flow,
    resolvePage: (url: string, tabId: number) => Promise<PageView>,
  ): Promise<PageView | null> {
    this.pending.set(tabId, check);
    try {
      const page = await resolvePage(url, tabId);
      const tab = await browser.tabs.get(tabId);
      if (tab.url !== url || this.pending.get(tabId) !== check) return null;
      // A same-URL reload can reuse both the tab id and the entire address.
      const current = await browser.tabs.sendMessage(
        tabId,
        { type: 'keyword.current', check },
        { frameId: 0 },
      );
      if (current !== true || this.pending.get(tabId) !== check) return null;
      return page.shouldBlock || page.cause === 'night'
        ? page
        : { ...blockDecision(flow), shouldBlock: true, cause: 'keyword' };
    } catch {
      return null;
    } finally {
      if (this.pending.get(tabId) === check) this.invalidate(tabId);
    }
  }
}
