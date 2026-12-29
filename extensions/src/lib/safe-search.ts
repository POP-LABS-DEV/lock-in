export const SAFE_SEARCH_RULE_ID_BASE = 20000;
export const SAFE_SEARCH_PRIORITY = 1;
export const DOMAIN_BLOCK_DNR_PRIORITY = 2;

const SEARCH_RESOURCE_TYPES = ['main_frame', 'sub_frame', 'xmlhttprequest'] as const;
type ResourceType = (typeof SEARCH_RESOURCE_TYPES)[number] | 'script' | 'other';

const GOOGLE_HOST = String.raw`(?:[a-z0-9-]+\.)?google\.(?:com\.[a-z]{2}|co\.[a-z]{2}|com|[a-z]{2})`;

type RedirectEntry = { regexFilter: string; params: { key: string; value: string }[] };

const REDIRECTS: RedirectEntry[] = [
  {
    regexFilter: `^https?://${GOOGLE_HOST}(?::[0-9]+)?/(?:(?:search|webhp|imghp|videohp|complete/search)(?:[/?#].*)?|\\?(?:[^#]*&)?q=[^#]*)$`,
    params: [{ key: 'safe', value: 'active' }],
  },
  {
    regexFilter: String.raw`^https?://(?:[a-z0-9-]+\.)*bing\.com/(?:images/search|videos/search|news/search|search|shop)(?:[/?#].*)?$`,
    params: [{ key: 'adlt', value: 'strict' }],
  },
  {
    regexFilter: String.raw`^https?://(?:(?:www|html|safe|lite)\.)?duckduckgo\.com/(?:(?:html|lite)/?)?\?(?:[^#]*&)?q=[^#]*$`,
    params: [{ key: 'kp', value: '1' }],
  },
  {
    regexFilter: String.raw`^https?://(?:[a-z0-9-]+\.)*search\.yahoo\.com/search(?:;[^?#]*)?(?:[/?#].*)?$`,
    params: [{ key: 'vm', value: 'r' }],
  },
  {
    regexFilter: String.raw`^https?://search\.brave\.com/(?:search|images|videos|news)(?:[/?#].*)?$`,
    params: [{ key: 'safesearch', value: 'strict' }],
  },
  {
    regexFilter: String.raw`^https?://(?:[a-z0-9-]+\.)?(?:yandex\.(?:com|ru|by|kz|uz)|ya\.ru)/search(?:[/?#].*)?$`,
    params: [{ key: 'family', value: 'yes' }],
  },
];

export type SafeSearchRule = {
  id: number;
  priority: number;
  action:
    | {
        type: 'redirect';
        redirect: {
          transform: { queryTransform: { addOrReplaceParams: { key: string; value: string }[] } };
        };
      }
    | {
        type: 'modifyHeaders';
        requestHeaders: { header: string; operation: 'set'; value: string }[];
      };
  condition: {
    regexFilter?: string;
    requestDomains?: string[];
    resourceTypes: ResourceType[];
  };
};

function redirectRule(entry: RedirectEntry, id: number): SafeSearchRule {
  return {
    id,
    priority: SAFE_SEARCH_PRIORITY,
    action: {
      type: 'redirect',
      redirect: { transform: { queryTransform: { addOrReplaceParams: entry.params } } },
    },
    condition: { regexFilter: entry.regexFilter, resourceTypes: [...SEARCH_RESOURCE_TYPES] },
  };
}

function youtubeRule(id: number): SafeSearchRule {
  return {
    id,
    priority: SAFE_SEARCH_PRIORITY,
    action: {
      type: 'modifyHeaders',
      requestHeaders: [{ header: 'YouTube-Restrict', operation: 'set', value: 'Strict' }],
    },
    condition: {
      requestDomains: [
        'youtube.com',
        'youtube-nocookie.com',
        'youtubekids.com',
        'youtubei.googleapis.com',
        'youtube.googleapis.com',
      ],
      resourceTypes: ['main_frame', 'sub_frame', 'xmlhttprequest', 'script', 'other'],
    },
  };
}

export function safeSearchRules(options: {
  forceSafeSearch: boolean;
  youtubeRestrictedMode: boolean;
}): SafeSearchRule[] {
  const rules = options.forceSafeSearch
    ? REDIRECTS.map((entry, index) => redirectRule(entry, SAFE_SEARCH_RULE_ID_BASE + index))
    : [];
  if (options.youtubeRestrictedMode) {
    rules.push(youtubeRule(SAFE_SEARCH_RULE_ID_BASE + REDIRECTS.length));
  }
  return rules;
}

export function applySafeSearch(urlString: string, enabled = false): string {
  if (!enabled) return urlString;
  let parsed: URL;
  try {
    parsed = new URL(urlString);
  } catch {
    return urlString;
  }
  for (const rule of safeSearchRules({
    forceSafeSearch: true,
    youtubeRestrictedMode: false,
  })) {
    const filter = rule.condition.regexFilter;
    if (!filter || rule.action.type !== 'redirect') continue;
    if (!new RegExp(filter, 'i').test(urlString)) continue;
    for (const param of rule.action.redirect.transform.queryTransform.addOrReplaceParams) {
      parsed.searchParams.set(param.key, param.value);
    }
    return parsed.toString();
  }
  return urlString;
}
