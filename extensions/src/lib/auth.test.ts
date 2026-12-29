import { describe, expect, it } from 'vitest';
import { buildDnrAuthAllowRules, isAuthExemptPath, isAuthNavigationExempt } from './auth';

describe('auth exemptions', () => {
  it('exempts real OAuth endpoints anchored at the start of the path', () => {
    expect(isAuthExemptPath('/oauth')).toBe(true);
    expect(isAuthExemptPath('/oauth/authorize')).toBe(true);
    expect(isAuthExemptPath('/oauth2')).toBe(true);
    expect(isAuthExemptPath('/dialog/oauth')).toBe(true);
    expect(isAuthExemptPath('/v19.0/dialog/oauth')).toBe(true);
    expect(isAuthExemptPath('/accounts/setsid')).toBe(true);
    expect(isAuthExemptPath('/.well-known/openid-configuration')).toBe(true);
    expect(isAuthNavigationExempt('facebook.com', '/dialog/oauth')).toBe(true);
  });

  it('does not exempt query-string or nested path tricks', () => {
    expect(isAuthExemptPath('/')).toBe(false);
    expect(isAuthExemptPath('/r/oauth')).toBe(false);
    expect(isAuthExemptPath('/user/oauth')).toBe(false);
    expect(isAuthExemptPath('/watch')).toBe(false);
    expect(isAuthNavigationExempt('reddit.com', '/r/all')).toBe(false);
    expect(isAuthNavigationExempt('evil.example', '/')).toBe(false);
    expect(isAuthNavigationExempt('login.evil.example', '/')).toBe(false);
    expect(isAuthNavigationExempt('login.reddit.com', '/')).toBe(false);
    expect(isAuthNavigationExempt('accounts.google.com', '/')).toBe(true);
    expect(isAuthNavigationExempt('accounts.youtube.com', '/accounts/SetSID')).toBe(true);
  });

  it('builds DNR allow rules that match the URL path and never the query string', () => {
    const rules = buildDnrAuthAllowRules(['reddit.com']);
    const pathRules = rules.filter((rule) => typeof rule.condition.regexFilter === 'string');
    expect(pathRules.length).toBeGreaterThan(0);
    expect(rules.some((rule) => rule.condition.urlFilter === '/oauth')).toBe(false);
    expect(rules.some((rule) => rule.condition.urlFilter === '||login.reddit.com^')).toBe(false);
    expect(rules.some((rule) => rule.condition.urlFilter === '||accounts.google.com^')).toBe(true);

    const oauth = pathRules.find(
      (rule) => rule.condition.regexFilter === '^https?://[^/?#]+/oauth(?:[/?#]|$)',
    );
    expect(oauth?.condition.regexFilter).toBeDefined();
    const re = new RegExp(oauth?.condition.regexFilter ?? '', 'i');
    expect(re.test('https://www.facebook.com/oauth')).toBe(true);
    expect(re.test('https://www.facebook.com/oauth/authorize')).toBe(true);
    expect(re.test('https://blocked.example/?x=/oauth')).toBe(false);
    expect(re.test('https://blocked.example/r/oauth')).toBe(false);
    expect(re.test('https://blocked.example/watch?next=/oauth')).toBe(false);
  });
});
