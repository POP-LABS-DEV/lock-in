export const DNR_AUTH_ALLOW_PRIORITY = 100;
export const DNR_AUTH_ALLOW_ID_BASE = 9000;

const AUTH_IDENTITY_HOSTS = [
  'accounts.google.com',
  'accounts.youtube.com',
  'accounts.blogger.com',
  'accounts.googleusercontent.com',
  'myaccount.google.com',
  'oauth2.googleapis.com',
  'oauthaccountmanager.googleapis.com',
  'openidconnect.googleapis.com',
  'securetoken.googleapis.com',
  'identitytoolkit.googleapis.com',
  'login.microsoftonline.com',
  'login.microsoft.com',
  'login.live.com',
  'login.windows.net',
  'login.partner.microsoftonline.cn',
  'login.microsoftonline.us',
  'account.microsoft.com',
  'appleid.apple.com',
  'idmsa.apple.com',
  'gsa.apple.com',
  'appleid.cdn-apple.com',
  'auth0.com',
  'okta.com',
  'okta-emea.com',
  'oktapreview.com',
  'accounts.spotify.com',
  'accounts.firefox.com',
  'account.proton.me',
  'login.gov',
];

const AUTH_OAUTH_PATH_PREFIXES = [
  '/accounts/setsid',
  '/accounts/setosid',
  '/accounts/checkconnection',
  '/accounts/rotatecookies',
  '/accounts/multilogin',
  '/servicelogin',
  '/o/oauth2',
  '/oauth',
  '/oauth2',
  '/signin/oauth',
  '/login/oauth',
  '/dialog/oauth',
  '/.well-known/openid-configuration',
  '/connect/authorize',
  '/connect/token',
  '/adfs/oauth2',
  '/application/o/authorize',
];

export function normalizeHost(raw: string): string {
  const trimmed = raw
    .trim()
    .toLowerCase()
    .replace(/^https?:\/\//, '')
    .replace(/^www\./, '');
  const host = trimmed.split('/')[0] ?? '';
  const noQuery = host.split('?')[0] ?? '';
  return (noQuery.split(':')[0] ?? '').replace(/\.$/, '');
}

function normalizePath(raw: string): string {
  let path = raw.trim().toLowerCase();
  if (!path) return '/';
  if (!path.startsWith('/')) path = `/${path}`;
  path = path.replace(/\/+$/, '').replace(/\.+$/, '');
  return path || '/';
}

function pathHasOauthSegment(path: string, prefix: string): boolean {
  return path === prefix || path.startsWith(`${prefix}/`);
}

const FACEBOOK_VERSIONED_OAUTH = /^\/v\d+(?:\.\d+)?\/dialog\/oauth(?:\/|$)/;

function escapeRegex(value: string): string {
  return value.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
}

function pathAnchoredAuthRegex(prefix: string): string {
  return `^https?://[^/?#]+${escapeRegex(prefix)}(?:[/?#]|$)`;
}

export function isAuthExemptHost(host: string): boolean {
  const normalized = normalizeHost(host);
  if (!normalized) return false;
  return AUTH_IDENTITY_HOSTS.some(
    (known) => normalized === known || normalized.endsWith(`.${known}`),
  );
}

export function isAuthExemptPath(path: string): boolean {
  const normalized = normalizePath(path);
  if (FACEBOOK_VERSIONED_OAUTH.test(normalized)) return true;
  return AUTH_OAUTH_PATH_PREFIXES.some((prefix) => pathHasOauthSegment(normalized, prefix));
}

export function isAuthNavigationExempt(host: string, path: string): boolean {
  return isAuthExemptHost(host) || isAuthExemptPath(path);
}

export type AuthAllowRule = {
  id: number;
  priority: number;
  action: { type: 'allow' };
  condition: {
    urlFilter?: string;
    regexFilter?: string;
    isUrlFilterCaseSensitive?: boolean;
    resourceTypes: ['main_frame'];
  };
};

export function buildDnrAuthAllowRules(_blockedHosts: string[] = []): AuthAllowRule[] {
  const hostFilters = new Set<string>();
  for (const host of AUTH_IDENTITY_HOSTS) hostFilters.add(`||${host}^`);
  const pathFilters = [
    ...AUTH_OAUTH_PATH_PREFIXES.map((prefix) => pathAnchoredAuthRegex(prefix)),
    '^https?://[^/?#]+/v[0-9]+(?:\\.[0-9]+)?/dialog/oauth(?:[/?#]|$)',
  ];
  const rules: AuthAllowRule[] = [];
  for (const urlFilter of [...hostFilters].sort()) {
    rules.push({
      id: DNR_AUTH_ALLOW_ID_BASE + rules.length,
      priority: DNR_AUTH_ALLOW_PRIORITY,
      action: { type: 'allow' },
      condition: { urlFilter, resourceTypes: ['main_frame'] },
    });
  }
  for (const regexFilter of [...pathFilters].sort()) {
    rules.push({
      id: DNR_AUTH_ALLOW_ID_BASE + rules.length,
      priority: DNR_AUTH_ALLOW_PRIORITY,
      action: { type: 'allow' },
      condition: {
        regexFilter,
        isUrlFilterCaseSensitive: false,
        resourceTypes: ['main_frame'],
      },
    });
  }
  return rules;
}
