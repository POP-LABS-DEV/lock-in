import { isSameOrSubdomain } from './policy';

export type FrontendMatch = {
  serviceId: string;
  frontend: string;
};

const SKIP_HOSTS = [
  'reddit.com',
  'discord.com',
  'discord.gg',
  'discordapp.com',
  'discordapp.net',
  't.me',
  'telegram.me',
  'telegram.org',
  'telegram.dog',
  'github.com',
  'gitlab.com',
  'codeberg.org',
  'wikipedia.org',
  'x.com',
  'twitter.com',
  'youtube.com',
  'youtu.be',
  'youtube-nocookie.com',
  'instagram.com',
  'tiktok.com',
  'twitch.tv',
  'pinterest.com',
  'facebook.com',
  'fb.com',
  'google.com',
  'bing.com',
  'duckduckgo.com',
  'search.brave.com',
];

const YT_ID_RE = /[?&]v=[A-Za-z0-9_-]{11}|\/embed\/[A-Za-z0-9_-]{11}/;
const YT_MEDIA_RE = /videoplayback|ytimg\.com|googlevideo\.com|\/channel\/UC[A-Za-z0-9_-]{22}/i;
const TIKTOK_VIDEO_PATH_RE = /\/@[^/]+\/video\/\d+/;

/**
 * Multi-signal, zero-network DOM/meta/URL detector for self-hosted and unlisted
 * alternative frontends. Returns null on canonical domains, SKIP domains, IPs, and localhost.
 */
export function detectAlternativeFrontend(doc: Document, url: string): FrontendMatch | null {
  let parsed: URL;
  try {
    parsed = new URL(url);
  } catch {
    return null;
  }
  if (parsed.protocol !== 'http:' && parsed.protocol !== 'https:') return null;
  const host = parsed.hostname.replace(/\.$/, '').toLowerCase();
  if (!host || isPrivateOrLocalHost(host)) return null;
  if (!host.includes('.') && !host.includes(':')) return null;
  if (SKIP_HOSTS.some((skip) => isSameOrSubdomain(host, skip))) return null;

  return (
    detectInvidious(doc) ??
    detectPiped(doc) ??
    detectNamedYouTubeFrontend(doc, parsed) ??
    detectNitter(doc) ??
    detectRedlib(doc) ??
    detectProxiTok(doc, parsed) ??
    detectProxigram(doc) ??
    detectSafeTwitch(doc) ??
    detectGenericYouTubeMirror(doc, parsed)
  );
}

function isPrivateOrLocalHost(host: string): boolean {
  if (host === 'localhost' || host.endsWith('.localhost') || host.endsWith('.local')) return true;
  const ipv4 = /^(\d{1,3})\.(\d{1,3})\.(\d{1,3})\.(\d{1,3})$/.exec(host);
  if (ipv4) {
    const octets = ipv4.slice(1).map((part) => Number(part));
    if (octets.some((n) => n > 255)) return true;
    const a = octets[0] ?? 0;
    const b = octets[1] ?? 0;
    if (a === 0 || a === 10 || a === 127) return true;
    if (a === 169 && b === 254) return true;
    if (a === 172 && b >= 16 && b <= 31) return true;
    if (a === 192 && b === 168) return true;
    return false;
  }
  if (host.includes(':')) {
    const normalized = host.toLowerCase();
    if (normalized === '::1' || normalized === '::') return true;
    if (
      normalized.startsWith('fe80:') ||
      normalized.startsWith('fc') ||
      normalized.startsWith('fd')
    ) {
      return true;
    }
    return false;
  }
  return false;
}

function attrLower(doc: Document, selector: string, attr: string): string {
  return doc.querySelector(selector)?.getAttribute(attr)?.toLowerCase() ?? '';
}

function hasHrefOrSrc(doc: Document, needle: string): boolean {
  const escaped = needle.toLowerCase();
  for (const el of doc.querySelectorAll(
    'a[href], script[src], link[href], source[src], img[src]',
  )) {
    const val = (el.getAttribute('href') ?? el.getAttribute('src') ?? '').toLowerCase();
    if (val.includes(escaped)) return true;
  }
  return false;
}

function detectInvidious(doc: Document): FrontendMatch | null {
  const searchTitle = attrLower(doc, 'link[rel="search"]', 'title');
  if (searchTitle.includes('invidious')) {
    return { serviceId: 'youtube', frontend: 'invidious' };
  }
  let signals = 0;
  if (doc.querySelector('#player-container')) signals += 1;
  if (
    hasHrefOrSrc(doc, 'iv-org/invidious') ||
    hasHrefOrSrc(doc, 'invidious.io') ||
    hasHrefOrSrc(doc, 'docs.invidious.io')
  ) {
    signals += 1;
  }
  if (attrLower(doc, 'meta[name="description"]', 'content').includes('invidious')) signals += 1;
  if (hasHrefOrSrc(doc, '/latest_version?id=') || hasHrefOrSrc(doc, '/api/v1/videos/')) {
    signals += 1;
  }
  if (doc.querySelector('a[href*="/watch?v="]') && doc.querySelector('#player, .video-js')) {
    signals += 1;
  }
  return signals >= 2 ? { serviceId: 'youtube', frontend: 'invidious' } : null;
}

function detectPiped(doc: Document): FrontendMatch | null {
  const siteName = attrLower(doc, 'meta[property="og:site_name"]', 'content');
  const appName = attrLower(doc, 'meta[name="application-name"]', 'content');
  const title = (doc.title ?? '').toLowerCase();
  const branded =
    siteName === 'piped' ||
    appName === 'piped' ||
    title === 'piped' ||
    title.endsWith(' - piped') ||
    hasHrefOrSrc(doc, 'teampiped/piped') ||
    hasHrefOrSrc(doc, 'pipedapi') ||
    hasHrefOrSrc(doc, 'pipedproxy');
  if (!branded) return null;
  if (
    doc.querySelector('a[href*="/watch?v="], a[href*="/trending"], #app, video') ||
    hasHrefOrSrc(doc, 'pipedapi') ||
    hasHrefOrSrc(doc, 'pipedproxy')
  ) {
    return { serviceId: 'youtube', frontend: 'piped' };
  }
  return null;
}

function detectNamedYouTubeFrontend(doc: Document, parsed: URL): FrontendMatch | null {
  const brands: Array<{ token: string; name: string }> = [
    { token: 'poketube', name: 'poketube' },
    { token: 'cloudtube', name: 'cloudtube' },
    { token: 'viewtube', name: 'viewtube' },
    { token: 'materialious', name: 'materialious' },
  ];
  const metaText =
    `${doc.title ?? ''} ${attrLower(doc, 'meta[property="og:site_name"]', 'content')} ${attrLower(doc, 'meta[name="application-name"]', 'content')}`.toLowerCase();
  const hasWatchOrVideo =
    YT_ID_RE.test(parsed.pathname + parsed.search) ||
    Boolean(doc.querySelector('video, a[href*="/watch?v="]'));
  if (!hasWatchOrVideo) return null;
  for (const { token, name } of brands) {
    if (metaText.includes(token) || hasHrefOrSrc(doc, token)) {
      return { serviceId: 'youtube', frontend: name };
    }
  }
  return null;
}

function detectNitter(doc: Document): FrontendMatch | null {
  const siteName = attrLower(doc, 'meta[property="og:site_name"]', 'content');
  if (siteName.includes('nitter') || siteName.includes('xcancel')) {
    return { serviceId: 'twitter', frontend: 'nitter' };
  }
  if (doc.querySelector('.timeline-item') && doc.querySelector('.tweet-content')) {
    return { serviceId: 'twitter', frontend: 'nitter' };
  }
  if (
    (hasHrefOrSrc(doc, 'zedeus/nitter') || hasHrefOrSrc(doc, 'nitter.net')) &&
    doc.querySelector('.tweet-body, .timeline, .tweet-header')
  ) {
    return { serviceId: 'twitter', frontend: 'nitter' };
  }
  return null;
}

function detectRedlib(doc: Document): FrontendMatch | null {
  if (doc.querySelector('#subreddit_info') && doc.querySelector('.post_title')) {
    return { serviceId: 'reddit', frontend: 'redlib' };
  }
  const hasRedditLinks = Boolean(doc.querySelector('a[href^="/r/"][href*="/comments/"]'));
  if (!hasRedditLinks) return null;
  const text = `${doc.title ?? ''} ${doc.querySelector('footer')?.textContent ?? ''}`.toLowerCase();
  for (const name of ['redlib', 'libreddit', 'teddit'] as const) {
    if (text.includes(name) || hasHrefOrSrc(doc, name)) {
      return { serviceId: 'reddit', frontend: name };
    }
  }
  return null;
}

function detectProxiTok(doc: Document, parsed: URL): FrontendMatch | null {
  const hasVideoPath =
    TIKTOK_VIDEO_PATH_RE.test(parsed.pathname) || Boolean(doc.querySelector('a[href*="/video/"]'));
  if (!hasVideoPath) return null;
  const text = `${doc.title ?? ''} ${doc.querySelector('footer')?.textContent ?? ''}`.toLowerCase();
  if (text.includes('proxitok') || hasHrefOrSrc(doc, 'proxitok')) {
    return { serviceId: 'tiktok', frontend: 'proxitok' };
  }
  return null;
}

function detectProxigram(doc: Document): FrontendMatch | null {
  const text = `${doc.title ?? ''} ${doc.querySelector('footer')?.textContent ?? ''}`.toLowerCase();
  if (
    (text.includes('proxigram') || hasHrefOrSrc(doc, 'proxigram')) &&
    doc.querySelector('a[href*="/p/"], a[href*="/reel/"], .profile, video, img')
  ) {
    return { serviceId: 'instagram', frontend: 'proxigram' };
  }
  return null;
}

function detectSafeTwitch(doc: Document): FrontendMatch | null {
  const text = `${doc.title ?? ''} ${doc.querySelector('footer')?.textContent ?? ''}`.toLowerCase();
  if (
    (text.includes('safetwitch') || hasHrefOrSrc(doc, 'safetwitch')) &&
    doc.querySelector('video, a[href*="/videos/"], #player')
  ) {
    return { serviceId: 'twitch', frontend: 'safetwitch' };
  }
  return null;
}

function detectGenericYouTubeMirror(doc: Document, parsed: URL): FrontendMatch | null {
  if (!YT_ID_RE.test(parsed.pathname + parsed.search)) return null;
  if (!doc.querySelector('video')) return null;
  const rootHtml = doc.documentElement?.innerHTML ?? '';
  if (YT_MEDIA_RE.test(rootHtml)) {
    return { serviceId: 'youtube', frontend: 'youtube-mirror' };
  }
  return null;
}
