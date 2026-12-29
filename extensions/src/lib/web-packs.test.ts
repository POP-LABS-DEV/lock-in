// @vitest-environment happy-dom
import { create } from '@bufbuild/protobuf';
import { describe, expect, it, vi } from 'vitest';
import {
  ApplyControlSchema,
  FilterCardsSchema,
  HideElementSchema,
  WebAppPackSchema,
  WebSurfaceRuleSchema,
} from '../gen/lockin/browser/v1/wire_pb';
import {
  CallSignalPatternSchema,
  WebControlKind,
  WebEntityRuleSchema,
} from '../gen/lockin/builtin/v1/phone_ui_pb';
import { SelectorRefSchema } from '../gen/lockin/extension/v1/selector_pb';
import { FlowSchema, SelectMode } from '../gen/lockin/policy/v1/flow_pb';
import {
  BlockActionSchema,
  RedirectActionSchema,
  ResponseLadderSchema,
  ResponseStepSchema,
} from '../gen/lockin/policy/v1/response_pb';
import { decidePage } from './policy';
import {
  applyFilterCards,
  applyTextAncestorHide,
  applyWebControl,
  extractDomSelectors,
  matchPackUrl,
  probeCallSignals,
  UNKNOWN_SENTINEL,
} from './web-packs';

function youtubePack() {
  return create(WebAppPackSchema, {
    extensionId: 'lock-in.extension.social.youtube',
    displayName: 'YouTube',
    hosts: ['youtube.com', 'm.youtube.com'],
    defaultRedirectSurface: 'subscriptions',
    surfaces: [
      create(WebSurfaceRuleSchema, {
        key: 'home',
        webPathPrefixes: ['youtube.com/'],
        webCanonicalUrl: 'https://www.youtube.com/',
      }),
      create(WebSurfaceRuleSchema, {
        key: 'shorts',
        webPathPrefixes: ['youtube.com/shorts'],
        webCanonicalUrl: 'https://www.youtube.com/shorts',
      }),
      create(WebSurfaceRuleSchema, {
        key: 'watch',
        webPathPrefixes: ['youtube.com/watch'],
      }),
      create(WebSurfaceRuleSchema, {
        key: 'subscriptions',
        webPathPrefixes: ['youtube.com/feed/subscriptions'],
        webCanonicalUrl: 'https://www.youtube.com/feed/subscriptions',
      }),
    ],
    entityRules: [
      create(WebEntityRuleSchema, {
        selectorKind: 'channel',
        hosts: ['youtube.com'],
        requiredSurfaceKeys: ['watch'],
        domSelectors: ['ytd-video-owner-renderer a[href^="/@"]'],
        domAttr: 'href',
        domValueRegex: '^/@([^/?#]+)',
        stripPrefix: '@',
        emitUnknownOnSurface: true,
      }),
      create(WebEntityRuleSchema, {
        selectorKind: 'channel',
        hosts: ['youtube.com'],
        urlPathRegex: '^/@([^/?#]+)',
        captureGroup: 1,
        stripPrefix: '@',
      }),
    ],
  });
}

function discordPack() {
  return create(WebAppPackSchema, {
    extensionId: 'lock-in.extension.social.discord',
    displayName: 'Discord',
    hosts: ['discord.com'],
    surfaces: [
      create(WebSurfaceRuleSchema, {
        key: 'dm_thread',
        webPathPrefixes: ['discord.com/channels/@me'],
      }),
      create(WebSurfaceRuleSchema, {
        key: 'server_channel',
        webPathPrefixes: ['discord.com/channels'],
      }),
    ],
    entityRules: [
      create(WebEntityRuleSchema, {
        selectorKind: 'server',
        hosts: ['discord.com'],
        urlPathRegex: '^/channels/(\\d+)',
        captureGroup: 1,
      }),
    ],
    callSignals: [
      create(CallSignalPatternSchema, {
        signalPrefix: '',
        webHosts: ['discord.com'],
        webActiveSelectors: ['[aria-label="Disconnect"]'],
        webTargetSelectors: ['.rtc-channel-name'],
      }),
    ],
  });
}

describe('web-packs generic runtime', () => {
  it('matches surfaces, URL entities, and emits __unknown__ fail-closed sentinel', () => {
    const yt = youtubePack();
    const shortsHits = matchPackUrl([yt], 'www.youtube.com', '/shorts/abc123');
    expect(shortsHits).toContainEqual({
      extensionId: yt.extensionId,
      kind: 'surface',
      key: 'shorts',
    });

    const channelHits = matchPackUrl([yt], 'www.youtube.com', '/@Veritasium/videos');
    expect(channelHits).toContainEqual({
      extensionId: yt.extensionId,
      kind: 'channel',
      key: 'Veritasium',
    });
    expect(channelHits).toContainEqual({
      extensionId: yt.extensionId,
      kind: 'surface',
      key: UNKNOWN_SENTINEL,
    });
  });

  it('extracts YouTube channel from DOM on /watch and supports allowlist policy', () => {
    const yt = youtubePack();
    document.body.innerHTML =
      '<ytd-video-owner-renderer><a href="/@Veritasium">Veritasium</a></ytd-video-owner-renderer>';

    const hits = extractDomSelectors([yt], document, 'www.youtube.com', '/watch');
    expect(hits).toContainEqual({
      extensionId: yt.extensionId,
      kind: 'channel',
      key: 'Veritasium',
    });

    const allowlistFlow = create(FlowSchema, {
      id: 'yt-allow-channels',
      enabled: true,
      selectMode: SelectMode.ALL_EXCEPT_LISTED,
      selects: [
        create(SelectorRefSchema, {
          extensionId: yt.extensionId,
          kind: 'channel',
          key: 'veritasium',
        }),
      ],
      respond: create(ResponseLadderSchema, {
        steps: [
          create(ResponseStepSchema, {
            fromAttempt: 1,
            action: { case: 'block', value: create(BlockActionSchema, {}) },
          }),
        ],
      }),
    });

    expect(
      decidePage([allowlistFlow], 'https://www.youtube.com/watch?v=123', [], [yt], hits).kind,
    ).toBe('allow');

    expect(
      decidePage(
        [allowlistFlow],
        'https://www.youtube.com/watch?v=999',
        [],
        [yt],
        [{ extensionId: yt.extensionId, kind: 'channel', key: 'MrBeast' }],
      ).kind,
    ).toBe('block');
  });

  it('resolves generic redirect URL from pack webCanonicalUrl', () => {
    const yt = youtubePack();
    const flow = create(FlowSchema, {
      id: 'yt-no-shorts',
      enabled: true,
      selects: [
        create(SelectorRefSchema, {
          extensionId: yt.extensionId,
          kind: 'surface',
          key: 'shorts',
        }),
      ],
      respond: create(ResponseLadderSchema, {
        steps: [
          create(ResponseStepSchema, {
            fromAttempt: 1,
            action: {
              case: 'redirect',
              value: create(RedirectActionSchema, {
                target: create(SelectorRefSchema, {
                  extensionId: yt.extensionId,
                  kind: 'surface',
                  key: 'subscriptions',
                }),
              }),
            },
          }),
        ],
      }),
    });

    const decision = decidePage([flow], 'https://www.youtube.com/shorts/xyz', [], [yt]);
    expect(decision.kind).toBe('block');
    if (decision.kind === 'block') {
      expect(decision.redirectUrl).toBe('https://www.youtube.com/feed/subscriptions');
    }
  });

  it('filters feed cards in allowlist and blocklist modes and hides text-matched shelves', () => {
    document.body.innerHTML = `
      <ytd-rich-item-renderer id="c1"><a class="ch" href="/@Veritasium">Veritasium</a></ytd-rich-item-renderer>
      <ytd-rich-item-renderer id="c2"><a class="ch" href="/@Clickbait">Clickbait</a></ytd-rich-item-renderer>
      <article id="reel-card"><span>Suggested Reels for you</span></article>
    `;

    const filter = create(FilterCardsSchema, {
      extensionId: 'lock-in.extension.social.youtube',
      entityKind: 'channel',
      cardSelector: 'ytd-rich-item-renderer',
      entitySelectors: ['a.ch'],
      entityAttr: 'href',
      entityRegex: '^/@([^/?#]+)',
      stripPrefix: '@',
      allowlistMode: true,
      keys: ['veritasium'],
    });

    const hiddenCount = applyFilterCards('f1', filter, document, '/');
    expect(hiddenCount).toBe(1);
    expect((document.getElementById('c1') as HTMLElement).style.display).not.toBe('none');
    expect((document.getElementById('c2') as HTMLElement).style.display).toBe('none');

    const textHide = create(HideElementSchema, {
      selector: 'article',
      ancestorSelector: 'article',
      matchText: ['Reels'],
    });
    expect(applyTextAncestorHide('h1', textHide, document, '/')).toBe(1);
    expect((document.getElementById('reel-card') as HTMLElement).style.display).toBe('none');
  });

  it('applies web auto-controls (Shorts rewrite & disable autoplay) and probes Discord call state', () => {
    const replace = vi.fn();
    const rewriteCtrl = create(ApplyControlSchema, {
      extensionId: 'lock-in.extension.social.youtube',
      controlKey: 'rewrite_shorts_to_watch',
      controlKind: WebControlKind.REWRITE_URL_PREFIX,
      params: { from_prefix: '/shorts/', to_template: '/watch?v={id}' },
    });
    expect(
      applyWebControl('c1', rewriteCtrl, document, {
        origin: 'https://www.youtube.com',
        pathname: '/shorts/dQw4w9WgXcQ',
        replace,
      }),
    ).toBe(true);
    expect(replace).toHaveBeenCalledWith('https://www.youtube.com/watch?v=dQw4w9WgXcQ');

    const openRedirect = create(ApplyControlSchema, {
      extensionId: 'lock-in.extension.social.youtube',
      controlKey: 'rewrite_shorts_to_watch',
      controlKind: WebControlKind.REWRITE_URL_PREFIX,
      params: { from_prefix: '/shorts/', to_template: '//evil.example/{id}' },
    });
    expect(
      applyWebControl('c-redir', openRedirect, document, {
        origin: 'https://www.youtube.com',
        pathname: '/shorts/dQw4w9WgXcQ',
        replace,
      }),
    ).toBe(false);

    const clicked = vi.fn();
    document.body.innerHTML =
      '<button class="ytp-autonav-toggle-button" aria-checked="true"></button>' +
      '<button aria-label="Disconnect"></button><span class="rtc-channel-name">Study VC</span>';
    document.querySelector('.ytp-autonav-toggle-button')?.addEventListener('click', clicked);
    const autoplayCtrl = create(ApplyControlSchema, {
      extensionId: 'lock-in.extension.social.youtube',
      controlKey: 'disable_autoplay',
      controlKind: WebControlKind.DISABLE_AUTOPLAY,
    });
    expect(
      applyWebControl('c2', autoplayCtrl, document, {
        origin: 'https://www.youtube.com',
        pathname: '/watch',
        replace,
      }),
    ).toBe(true);
    expect(clicked).toHaveBeenCalledTimes(1);

    const callHits = probeCallSignals([discordPack()], document, 'discord.com');
    expect(callHits).toEqual([
      {
        extensionId: 'lock-in.extension.social.discord',
        signalPrefix: '',
        active: true,
        target: 'Study VC',
      },
    ]);
  });
});
