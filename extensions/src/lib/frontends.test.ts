// @vitest-environment happy-dom
import { describe, expect, it } from 'vitest';
import { detectAlternativeFrontend } from './frontends';

function makeDoc(html: string, title = ''): Document {
  const parser = new DOMParser();
  const doc = parser.parseFromString(
    `<!doctype html><html><head><title>${title}</title></head><body>${html}</body></html>`,
    'text/html',
  );
  return doc;
}

describe('detectAlternativeFrontend', () => {
  it('detects an unlisted Invidious instance', () => {
    const doc = new DOMParser().parseFromString(
      '<html><head><link rel="search" title="Invidious" href="/opensearch.xml"></head><body><div id="player-container"></div></body></html>',
      'text/html',
    );
    expect(
      detectAlternativeFrontend(doc, 'https://inv.private.example/watch?v=dQw4w9WgXcQ'),
    ).toEqual({
      serviceId: 'youtube',
      frontend: 'invidious',
    });
  });

  it('detects Piped, Nitter, Redlib, ProxiTok, and generic YouTube mirrors', () => {
    const piped = new DOMParser().parseFromString(
      '<html><head><title>Video - Piped</title></head><body><div id="app"></div><a href="/watch?v=dQw4w9WgXcQ">v</a></body></html>',
      'text/html',
    );
    expect(
      detectAlternativeFrontend(piped, 'https://piped.custom.example/watch?v=dQw4w9WgXcQ'),
    ).toEqual({
      serviceId: 'youtube',
      frontend: 'piped',
    });

    const nitter = new DOMParser().parseFromString(
      '<html><head><meta property="og:site_name" content="Nitter"></head><body><div class="timeline-item"><div class="tweet-content">hi</div></div></body></html>',
      'text/html',
    );
    expect(detectAlternativeFrontend(nitter, 'https://xc.custom.example/user')).toEqual({
      serviceId: 'twitter',
      frontend: 'nitter',
    });

    const redlib = makeDoc(
      '<div id="subreddit_info"></div><div class="post_title">Post</div><a href="/r/rust/comments/abc/title">link</a>',
    );
    expect(detectAlternativeFrontend(redlib, 'https://rl.custom.example/r/rust')).toEqual({
      serviceId: 'reddit',
      frontend: 'redlib',
    });

    const proxitok = makeDoc(
      '<a href="/@user/video/123456">vid</a><footer>Powered by ProxiTok</footer>',
    );
    expect(
      detectAlternativeFrontend(proxitok, 'https://pt.custom.example/@user/video/123456'),
    ).toEqual({
      serviceId: 'tiktok',
      frontend: 'proxitok',
    });

    const generic = makeDoc(
      '<video src="/videoplayback?id=1"></video><a href="/channel/UC_x5XG1OV2P6uZZ5FSM9Ttw">ch</a>',
    );
    expect(
      detectAlternativeFrontend(generic, 'https://ytmirror.example/watch?v=dQw4w9WgXcQ'),
    ).toEqual({
      serviceId: 'youtube',
      frontend: 'youtube-mirror',
    });
  });

  it('never false-positives on GitHub repos, Wikipedia articles, canonical hosts, or normal blogs', () => {
    const github = new DOMParser().parseFromString(
      '<html><head><link rel="search" title="GitHub" href="/opensearch.xml"></head><body><a href="https://github.com/iv-org/invidious">invidious</a><div id="player-container"></div></body></html>',
      'text/html',
    );
    expect(detectAlternativeFrontend(github, 'https://github.com/iv-org/invidious')).toBeNull();

    const wikipedia = makeDoc(
      '<p>Invidious is a free software alternative frontend to YouTube.</p><a href="https://docs.invidious.io">docs</a>',
      'Invidious - Wikipedia',
    );
    expect(
      detectAlternativeFrontend(wikipedia, 'https://en.wikipedia.org/wiki/Invidious'),
    ).toBeNull();

    const blog = makeDoc(
      '<article><h1>My travel video</h1><video src="/media/trip.mp4"></video></article>',
      'Travel Blog',
    );
    expect(detectAlternativeFrontend(blog, 'https://blog.example.com/posts/trip')).toBeNull();

    const canonical = makeDoc('<div id="player-container"></div>');
    expect(
      detectAlternativeFrontend(canonical, 'https://www.youtube.com/watch?v=dQw4w9WgXcQ'),
    ).toBeNull();
  });

  it('detects alternative frontends on public IP addresses and skips private hosts', () => {
    const doc = new DOMParser().parseFromString(
      '<html><head><link rel="search" title="Invidious" href="/opensearch.xml"></head><body><div id="player-container"></div></body></html>',
      'text/html',
    );
    expect(detectAlternativeFrontend(doc, 'https://8.8.8.8/watch?v=dQw4w9WgXcQ')).toEqual({
      serviceId: 'youtube',
      frontend: 'invidious',
    });
    expect(detectAlternativeFrontend(doc, 'https://127.0.0.1/watch?v=dQw4w9WgXcQ')).toBeNull();
    expect(detectAlternativeFrontend(doc, 'https://192.168.1.10/watch?v=dQw4w9WgXcQ')).toBeNull();
    expect(detectAlternativeFrontend(doc, 'https://10.0.0.5/watch?v=dQw4w9WgXcQ')).toBeNull();
    expect(detectAlternativeFrontend(doc, 'http://localhost/watch?v=dQw4w9WgXcQ')).toBeNull();
  });
});
