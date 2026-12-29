import { describe, expect, it } from 'vitest';
import shipped from '../../public/rules/safe-search.json' with { type: 'json' };
import { DNR_AUTH_ALLOW_PRIORITY } from './auth';
import {
  applySafeSearch,
  DOMAIN_BLOCK_DNR_PRIORITY,
  SAFE_SEARCH_PRIORITY,
  SAFE_SEARCH_RULE_ID_BASE,
  safeSearchRules,
} from './safe-search';

function param(url: string, key: string): string | null {
  return new URL(applySafeSearch(url, true)).searchParams.get(key);
}

describe('safe search redirects', () => {
  it('pins Google to Filter, including country hosts and a turned-off query', () => {
    expect(param('https://www.google.com/search?q=cat&safe=off', 'safe')).toBe('active');
    expect(param('https://www.google.com/search?q=cat&safe=off', 'q')).toBe('cat');
    expect(param('https://google.co.uk/search?q=cat', 'safe')).toBe('active');
    expect(param('https://www.google.com.au/search?q=cat', 'safe')).toBe('active');
    expect(param('https://www.google.ca/search?q=cat', 'safe')).toBe('active');
    expect(param('https://www.google.com.br/search?q=cat', 'safe')).toBe('active');
    expect(param('https://WWW.Google.CA/Search?q=Cat', 'safe')).toBe('active');
    expect(param('https://www.google.com/?q=cat', 'safe')).toBe('active');
    expect(param('http://www.google.de/complete/search?q=cat&client=firefox', 'safe')).toBe(
      'active',
    );
  });

  it('leaves ordinary Google pages alone', () => {
    expect(applySafeSearch('https://mail.google.com/mail/u/0/')).toBe(
      'https://mail.google.com/mail/u/0/',
    );
    expect(applySafeSearch('https://accounts.google.com/signin')).toBe(
      'https://accounts.google.com/signin',
    );
    expect(applySafeSearch('https://www.google.com/')).toBe('https://www.google.com/');
    expect(applySafeSearch('https://google.com.evil.com/search?q=cat')).toBe(
      'https://google.com.evil.com/search?q=cat',
    );
  });

  it('leaves searches unchanged when Force Safe Search is off', () => {
    const url = 'https://www.google.com/search?q=cat&safe=off';
    expect(applySafeSearch(url)).toBe(url);
  });

  it('pins Bing, DuckDuckGo, Yahoo, Brave, and Yandex to strict', () => {
    expect(param('https://www.bing.com/search?q=cat&adlt=off', 'adlt')).toBe('strict');
    expect(param('https://www.bing.com/images/search?q=cat', 'adlt')).toBe('strict');
    expect(param('https://duckduckgo.com/?q=cat&kp=-2', 'kp')).toBe('1');
    expect(param('https://html.duckduckgo.com/html/?q=cat', 'kp')).toBe('1');
    expect(param('https://lite.duckduckgo.com/lite/?q=cat', 'kp')).toBe('1');
    expect(param('https://search.yahoo.com/search?p=cat', 'vm')).toBe('r');
    expect(param('https://images.search.yahoo.com/search/images?p=cat', 'vm')).toBe('r');
    expect(param('https://search.brave.com/search?q=cat&safesearch=off', 'safesearch')).toBe(
      'strict',
    );
    expect(param('https://yandex.ru/search/?text=cat', 'family')).toBe('yes');
    expect(param('https://ya.ru/search/?text=cat', 'family')).toBe('yes');
  });

  it('does not rewrite non-search pages on those hosts', () => {
    expect(applySafeSearch('https://duckduckgo.com/settings')).toBe(
      'https://duckduckgo.com/settings',
    );
    expect(applySafeSearch('https://www.bing.com/')).toBe('https://www.bing.com/');
    expect(applySafeSearch('https://example.com/search?q=cat')).toBe(
      'https://example.com/search?q=cat',
    );
  });
});

describe('safe search rule set', () => {
  const rules = safeSearchRules({ forceSafeSearch: true, youtubeRestrictedMode: true });

  it('adds YouTube Restricted Mode only when its setting is on', () => {
    const youtubeOnly = safeSearchRules({ forceSafeSearch: false, youtubeRestrictedMode: true });
    const youtube = youtubeOnly.find((rule) => rule.action.type === 'modifyHeaders');
    expect(youtube?.action.type === 'modifyHeaders' && youtube.action.requestHeaders).toEqual([
      { header: 'YouTube-Restrict', operation: 'set', value: 'Strict' },
    ]);
    expect(youtube?.condition.requestDomains).toEqual(
      expect.arrayContaining(['youtube.com', 'youtubei.googleapis.com', 'youtubekids.com']),
    );
    expect(safeSearchRules({ forceSafeSearch: true, youtubeRestrictedMode: false })).toHaveLength(
      6,
    );
    expect(safeSearchRules({ forceSafeSearch: false, youtubeRestrictedMode: false })).toEqual([]);
  });

  it('stays under domain blocks and clear of the auth-allow id range', () => {
    expect(SAFE_SEARCH_PRIORITY).toBeLessThan(DOMAIN_BLOCK_DNR_PRIORITY);
    expect(DOMAIN_BLOCK_DNR_PRIORITY).toBeLessThan(DNR_AUTH_ALLOW_PRIORITY);
    const ids = rules.map((rule) => rule.id);
    expect(new Set(ids).size).toBe(ids.length);
    expect(Math.min(...ids)).toBe(SAFE_SEARCH_RULE_ID_BASE);
    expect(rules.every((rule) => rule.priority === SAFE_SEARCH_PRIORITY)).toBe(true);
  });

  it('ships no always-on static rules', () => {
    expect(shipped).toEqual([]);
    expect(rules).toHaveLength(7);
  });
});
