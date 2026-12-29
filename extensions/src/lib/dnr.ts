import type { ServiceHostGroup } from '../gen/lockin/browser/v1/wire_pb';
import type { Flow } from '../gen/lockin/policy/v1/flow_pb';
import { type AuthAllowRule, buildDnrAuthAllowRules } from './auth';
import { type DnrBlock, dnrBlocks } from './policy';
import { DOMAIN_BLOCK_DNR_PRIORITY, safeSearchRules } from './safe-search';

const DOMAIN_BLOCK_ID_BASE = 1000;
export const SUBFRAME_BLOCK_ID_BASE = 10000;
const DNR_MAX_RULES = 4000;

export type DomainBlockRule = {
  id: number;
  priority: number;
  action: { type: 'redirect'; redirect: { extensionPath: string } };
  condition: { urlFilter: string; resourceTypes: ['main_frame'] };
};

export type SubframeBlockRule = {
  id: number;
  priority: number;
  action: { type: 'block' };
  condition: { urlFilter: string; resourceTypes: ['sub_frame'] };
};

export function policyDnrRules(
  flows: Flow[],
  options: { forceSafeSearch: boolean; youtubeRestrictedMode: boolean },
  serviceHosts: ServiceHostGroup[] = [],
) {
  const safeSearch = safeSearchRules(options);
  return [...dynamicRules(dnrBlocks(flows, serviceHosts), safeSearch.length), ...safeSearch];
}

export function dynamicRules(
  blocks: DnrBlock[],
  reservedRuleCount = 0,
): Array<AuthAllowRule | DomainBlockRule | SubframeBlockRule> {
  const hosts = blocks.map((block) => block.host);
  const allow = buildDnrAuthAllowRules(hosts);
  const room = Math.max(0, DNR_MAX_RULES - allow.length - reservedRuleCount);
  const maxHosts = Math.floor(room / 2);
  const scoped = blocks.slice(0, maxHosts);
  const domain = scoped.map((block, index) => domainRule(block, index));
  const subframes = scoped.map((block, index) => subframeRule(block, index));
  return [...allow.slice(0, DNR_MAX_RULES), ...domain, ...subframes];
}

function domainRule(block: DnrBlock, index: number): DomainBlockRule {
  const headline = encodeURIComponent(block.headline);
  const flow = encodeURIComponent(block.flowId);
  const host = encodeURIComponent(block.host);
  return {
    id: DOMAIN_BLOCK_ID_BASE + index,
    priority: DOMAIN_BLOCK_DNR_PRIORITY,
    action: {
      type: 'redirect',
      redirect: { extensionPath: `/blocked.html?flow=${flow}&headline=${headline}&host=${host}` },
    },
    condition: { urlFilter: `||${block.host}^`, resourceTypes: ['main_frame'] },
  };
}

function subframeRule(block: DnrBlock, index: number): SubframeBlockRule {
  return {
    id: SUBFRAME_BLOCK_ID_BASE + index,
    priority: DOMAIN_BLOCK_DNR_PRIORITY,
    action: { type: 'block' },
    condition: { urlFilter: `||${block.host}^`, resourceTypes: ['sub_frame'] },
  };
}
