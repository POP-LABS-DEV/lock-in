import { create } from '@bufbuild/protobuf';
import { describe, expect, it } from 'vitest';
import { ServiceHostGroupSchema } from '../gen/lockin/browser/v1/wire_pb';
import { SelectorRefSchema } from '../gen/lockin/extension/v1/selector_pb';
import { type Flow, FlowSchema, SelectMode } from '../gen/lockin/policy/v1/flow_pb';
import { GateSchema, ScheduleGateSchema } from '../gen/lockin/policy/v1/gate_pb';
import {
  BlockActionSchema,
  ExplanationSchema,
  ResponseLadderSchema,
  ResponseStepSchema,
  WarnActionSchema,
} from '../gen/lockin/policy/v1/response_pb';
import { DNR_AUTH_ALLOW_PRIORITY } from './auth';
import { dynamicRules, policyDnrRules, SUBFRAME_BLOCK_ID_BASE } from './dnr';
import { decidePage, dnrBlocks, isSameOrSubdomain } from './policy';
import { DOMAIN_BLOCK_DNR_PRIORITY } from './safe-search';

const WEB = 'lockin.builtin.web';

function hostRef(key: string, allowPaths = '') {
  return create(SelectorRefSchema, {
    extensionId: WEB,
    kind: 'host',
    key,
    params: allowPaths ? { allow_paths: allowPaths } : {},
  });
}

function hostFlow(id: string, key: string, allowPaths = ''): Flow {
  return create(FlowSchema, {
    id,
    enabled: true,
    title: id,
    explanation: create(ExplanationSchema, {
      headline: `${id} is blocked.`,
      detail: 'until later',
    }),
    selects: [hostRef(key, allowPaths)],
  });
}

describe('host rules', () => {
  it('matches a domain and its subdomains the way the core does', () => {
    expect(isSameOrSubdomain('old.reddit.com', 'reddit.com')).toBe(true);
    expect(isSameOrSubdomain('notreddit.com', 'reddit.com')).toBe(false);
    expect(isSameOrSubdomain('reddit.com', 'old.reddit.com')).toBe(false);
    const reddit = hostFlow('reddit', 'reddit.com');
    expect(decidePage([reddit], 'https://old.reddit.com/r/all').kind).toBe('block');
    expect(decidePage([reddit], 'https://notreddit.com/').kind).toBe('allow');
    expect(decidePage([reddit], 'https://www.youtube.com/watch?v=1').kind).toBe('allow');
  });

  it('leaves login hops open when the parent host is blocked', () => {
    const youtube = hostFlow('yt', 'youtube.com');
    expect(decidePage([youtube], 'https://accounts.youtube.com/accounts/SetSID').kind).toBe(
      'allow',
    );
    expect(decidePage([youtube], 'https://www.youtube.com/watch?v=1').kind).toBe('block');
    const facebook = hostFlow('fb', 'facebook.com');
    expect(decidePage([facebook], 'https://www.facebook.com/dialog/oauth').kind).toBe('allow');
    expect(decidePage([facebook], 'https://www.facebook.com/v19.0/dialog/oauth').kind).toBe(
      'allow',
    );
    expect(decidePage([facebook], 'https://www.facebook.com/reel/1?x=/oauth').kind).toBe('block');
    expect(decidePage([facebook], 'https://www.facebook.com/r/oauth').kind).toBe('block');
    expect(decidePage([facebook], 'https://www.facebook.com/reel/1').kind).toBe('block');
    const reddit = hostFlow('reddit', 'reddit.com');
    expect(decidePage([reddit], 'https://login.reddit.com/').kind).toBe('block');
    expect(decidePage([reddit], 'https://login.evil.example/').kind).toBe('allow');
    const evil = hostFlow('evil', 'evil.example');
    expect(decidePage([evil], 'https://login.evil.example/').kind).toBe('block');
  });

  it('honors path exceptions and host exceptions', () => {
    const reddit = hostFlow('reddit', 'reddit.com', '/r/all');
    expect(decidePage([reddit], 'https://reddit.com/r/all').kind).toBe('allow');
    expect(decidePage([reddit], 'https://reddit.com/r/all/hot').kind).toBe('allow');
    expect(decidePage([reddit], 'https://reddit.com/r/popular').kind).toBe('block');
    const withException = create(FlowSchema, {
      id: 'reddit',
      enabled: true,
      selects: [hostRef('reddit.com')],
      exceptions: [hostRef('old.reddit.com')],
    });
    expect(decidePage([withException], 'https://old.reddit.com/').kind).toBe('allow');
    expect(decidePage([withException], 'https://www.reddit.com/').kind).toBe('block');
    expect(dnrBlocks([reddit, withException])).toEqual([]);
  });

  it('asks the host for a schedule or a blocklist', () => {
    const scheduled = create(FlowSchema, {
      id: 'reddit',
      enabled: true,
      selects: [hostRef('reddit.com')],
      gate: create(GateSchema, {
        kind: { case: 'schedule', value: create(ScheduleGateSchema, {}) },
      }),
    });
    expect(decidePage([scheduled], 'https://reddit.com/').kind).toBe('ask');
    const list = create(FlowSchema, {
      id: 'adult',
      enabled: true,
      selects: [create(SelectorRefSchema, { extensionId: WEB, kind: 'list', key: 'adult' })],
    });
    const asked = decidePage([list], 'https://example.com/');
    expect(asked).toEqual({ kind: 'ask', failClosed: true });

    const extList = create(FlowSchema, {
      id: 'streaming',
      enabled: true,
      selects: [
        create(SelectorRefSchema, {
          extensionId: 'lock-in.extension.list.streaming-sites',
          kind: 'list',
          key: 'streaming-sites',
        }),
      ],
    });
    expect(decidePage([extList], 'https://example.com/')).toEqual({
      kind: 'ask',
      failClosed: true,
    });

    const profiledList = create(FlowSchema, {
      id: 'adult-profile',
      enabled: true,
      profileId: 'profile-safety',
      selects: [
        create(SelectorRefSchema, {
          extensionId: 'lock-in.extension.list.porn',
          kind: 'list',
          key: 'porn',
        }),
      ],
    });
    expect(decidePage([profiledList], 'https://example.com/')).toEqual({
      kind: 'ask',
      failClosed: false,
    });

    const profiled = create(FlowSchema, {
      id: 'media-youtube',
      enabled: true,
      profileId: 'profile-media',
      selects: [hostRef('youtube.com')],
    });
    expect(decidePage([profiled], 'https://youtube.com/').kind).toBe('ask');
    expect(dnrBlocks([profiled])).toEqual([]);
  });

  it('does not block a warn, a disabled flow, or an allowlist member', () => {
    const warn = create(FlowSchema, {
      id: 'reddit',
      enabled: true,
      selects: [hostRef('reddit.com')],
      respond: create(ResponseLadderSchema, {
        steps: [
          create(ResponseStepSchema, {
            fromAttempt: 1,
            action: { case: 'warn', value: create(WarnActionSchema, {}) },
          }),
        ],
      }),
    });
    expect(decidePage([warn], 'https://reddit.com/').kind).toBe('allow');
    const off = create(FlowSchema, {
      id: 'reddit',
      enabled: false,
      selects: [hostRef('reddit.com')],
    });
    expect(decidePage([off], 'https://reddit.com/').kind).toBe('allow');
    const allowlist = create(FlowSchema, {
      id: 'study',
      enabled: true,
      selectMode: SelectMode.ALL_EXCEPT_LISTED,
      selects: [hostRef('en.wikipedia.org')],
      explanation: create(ExplanationSchema, { headline: 'Only Wikipedia.' }),
    });
    expect(decidePage([allowlist], 'https://en.wikipedia.org/wiki/X').kind).toBe('allow');
    expect(decidePage([allowlist], 'https://reddit.com/').kind).toBe('block');
  });

  it('keeps a block step when the ladder also warns', () => {
    const flow = create(FlowSchema, {
      id: 'reddit',
      enabled: true,
      selects: [hostRef('reddit.com')],
      respond: create(ResponseLadderSchema, {
        steps: [
          create(ResponseStepSchema, {
            fromAttempt: 1,
            action: { case: 'block', value: create(BlockActionSchema, {}) },
            explanation: create(ExplanationSchema, { headline: 'Reddit stays closed.' }),
          }),
        ],
      }),
    });
    expect(decidePage([flow], 'https://reddit.com/')).toMatchObject({
      kind: 'block',
      headline: 'Reddit stays closed.',
    });
  });

  it('puts ungated hosts into dynamic rules under the auth allows', () => {
    const blocks = dnrBlocks([hostFlow('yt', 'youtube.com'), hostFlow('ex', 'example.com')]);
    expect(blocks.map((block) => block.host)).toEqual(['example.com', 'youtube.com']);
    const rules = dynamicRules(blocks);
    expect(
      rules.some(
        (rule) => 'urlFilter' in rule.condition && rule.condition.urlFilter === '||youtube.com^',
      ),
    ).toBe(true);
    expect(rules.some((rule) => rule.condition.urlFilter === '||accounts.youtube.com^')).toBe(true);
    expect(
      rules.some(
        (rule) =>
          'regexFilter' in rule.condition &&
          typeof rule.condition.regexFilter === 'string' &&
          rule.condition.regexFilter.includes('/accounts/setsid'),
      ),
    ).toBe(true);
    const domain = rules.find((rule) => rule.condition.urlFilter === '||youtube.com^');
    const auth = rules.find((rule) => rule.condition.urlFilter === '||accounts.youtube.com^');
    expect(domain?.priority).toBe(DOMAIN_BLOCK_DNR_PRIORITY);
    expect(auth?.priority).toBe(DNR_AUTH_ALLOW_PRIORITY);
    expect((auth?.priority ?? 0) > (domain?.priority ?? 0)).toBe(true);
  });

  it('installs direct host blocks alongside the configured search rules', () => {
    const rules = policyDnrRules([hostFlow('yt', 'youtube.com')], {
      forceSafeSearch: false,
      youtubeRestrictedMode: true,
    });
    expect(
      rules.some(
        (rule) => 'urlFilter' in rule.condition && rule.condition.urlFilter === '||youtube.com^',
      ),
    ).toBe(true);
    expect(rules.some((rule) => rule.id === 20_006)).toBe(true);
  });

  it('does not block the pairing page', () => {
    const reddit = hostFlow('reddit', 'reddit.com');
    const pairing = 'http://127.0.0.1:8796/pair?app_id=firefox&pairing_token=abc';
    expect(decidePage([reddit], pairing).kind).toBe('allow');
    expect(
      decidePage(
        [reddit],
        'https://reddit.com/?app_id=x&pairing_token=abc&socket=ws://127.0.0.1:8796/ext',
      ).kind,
    ).toBe('block');
  });

  it('supports path-scoped Instagram blocking and DM-only in-site redirect', () => {
    const reelsOnly = hostFlow('ig-reels', 'instagram.com/reels');
    expect(decidePage([reelsOnly], 'https://www.instagram.com/reels/abc/').kind).toBe('block');
    expect(decidePage([reelsOnly], 'https://www.instagram.com/direct/inbox/').kind).toBe('allow');
    expect(dnrBlocks([reelsOnly])).toEqual([]);

    const dmOnly = create(FlowSchema, {
      id: 'ig-dm-only',
      enabled: true,
      selects: [
        create(SelectorRefSchema, {
          extensionId: 'lockin.builtin.web',
          kind: 'host',
          key: 'instagram.com',
          params: { allow_paths: '/direct' },
        }),
      ],
      respond: create(ResponseLadderSchema, {
        steps: [
          create(ResponseStepSchema, {
            fromAttempt: 1,
            action: {
              case: 'redirect',
              value: {
                target: create(SelectorRefSchema, {
                  extensionId: 'lock-in.extension.social.instagram',
                  kind: 'surface',
                  key: 'direct',
                }),
              },
            },
          }),
        ],
      }),
    });
    expect(decidePage([dmOnly], 'https://www.instagram.com/direct/inbox/').kind).toBe('allow');
    expect(decidePage([dmOnly], 'https://www.instagram.com/explore/')).toMatchObject({
      kind: 'block',
      flowId: 'ig-dm-only',
      redirectUrl: 'https://www.instagram.com/direct/inbox/',
    });
    expect(dnrBlocks([dmOnly])).toEqual([]);
  });

  it('evaluates Instagram social_app profile and story_author exceptions on web', () => {
    const profileRule = create(FlowSchema, {
      id: 'ig-profiles-except-alice',
      enabled: true,
      selects: [
        create(SelectorRefSchema, {
          extensionId: 'lock-in.extension.social.instagram',
          kind: 'surface',
          key: 'other_profile',
        }),
        create(SelectorRefSchema, {
          extensionId: 'lock-in.extension.social.instagram',
          kind: 'surface',
          key: 'stories',
        }),
      ],
      exceptions: [
        create(SelectorRefSchema, {
          extensionId: 'lock-in.extension.social.instagram',
          kind: 'profile',
          key: '@alice',
        }),
        create(SelectorRefSchema, {
          extensionId: 'lock-in.extension.social.instagram',
          kind: 'story_author',
          key: 'alice',
        }),
      ],
    });
    expect(decidePage([profileRule], 'https://www.instagram.com/alice/').kind).toBe('allow');
    expect(decidePage([profileRule], 'https://www.instagram.com/bob/').kind).toBe('block');
    expect(decidePage([profileRule], 'https://www.instagram.com/stories/alice/123/').kind).toBe(
      'allow',
    );
    expect(decidePage([profileRule], 'https://www.instagram.com/stories/bob/123/').kind).toBe(
      'block',
    );
  });

  it('expands whole-host blocks across serviceHosts, emits sub_frame DNR rules, and respects exceptions', () => {
    const serviceHosts = [
      create(ServiceHostGroupSchema, {
        serviceId: 'youtube',
        canonicalHosts: ['youtube.com', 'youtu.be', 'youtube-nocookie.com'],
        aliasHosts: ['inv.nadeko.net', 'googlevideo.com', 'farside.link'],
      }),
    ];
    const ytWhole = hostFlow('yt-whole', 'youtube.com');
    const ytShorts = hostFlow('yt-shorts', 'youtube.com/shorts');
    const ytWithException = create(FlowSchema, {
      id: 'yt-except',
      enabled: true,
      selects: [hostRef('youtube.com')],
      exceptions: [hostRef('inv.nadeko.net')],
    });

    // Whole-host rule blocks alt-frontends and media hosts; path-scoped Shorts rule does not.
    expect(decidePage([ytWhole], 'https://inv.nadeko.net/watch?v=1', serviceHosts).kind).toBe(
      'block',
    );
    expect(decidePage([ytWhole], 'https://farside.link/invidious', serviceHosts).kind).toBe(
      'block',
    );
    expect(decidePage([ytShorts], 'https://inv.nadeko.net/watch?v=1', serviceHosts).kind).toBe(
      'allow',
    );
    expect(
      decidePage([ytWithException], 'https://inv.nadeko.net/watch?v=1', serviceHosts).kind,
    ).toBe('allow');

    // DNR blocks emit both main_frame redirect and sub_frame block for canonical + alias hosts.
    const rules = policyDnrRules(
      [ytWhole],
      { forceSafeSearch: false, youtubeRestrictedMode: false },
      serviceHosts,
    );
    const hasMain = (host: string) =>
      rules.some(
        (r) =>
          'urlFilter' in r.condition &&
          r.condition.urlFilter === `||${host}^` &&
          (r.condition.resourceTypes as readonly string[]).includes('main_frame'),
      );
    const hasSub = (host: string) =>
      rules.some(
        (r) =>
          r.id >= SUBFRAME_BLOCK_ID_BASE &&
          r.action.type === 'block' &&
          'urlFilter' in r.condition &&
          r.condition.urlFilter === `||${host}^` &&
          (r.condition.resourceTypes as readonly string[]).includes('sub_frame'),
      );
    expect(hasMain('youtube.com')).toBe(true);
    expect(hasSub('youtube.com')).toBe(true);
    expect(hasSub('youtube-nocookie.com')).toBe(true);
    expect(hasMain('inv.nadeko.net')).toBe(true);
    expect(hasSub('inv.nadeko.net')).toBe(true);
  });
});
