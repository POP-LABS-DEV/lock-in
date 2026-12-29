import { create } from '@bufbuild/protobuf';
import { describe, expect, it } from 'vitest';
import { SelectorRefSchema } from '../gen/lockin/extension/v1/selector_pb';
import { type Flow, FlowSchema } from '../gen/lockin/policy/v1/flow_pb';
import {
  BlockActionSchema,
  ExplanationSchema,
  ResponseLadderSchema,
  ResponseStepSchema,
} from '../gen/lockin/policy/v1/response_pb';
import {
  browserKeywordRules,
  decideKeyword,
  keywordHaystack,
  keywordMatches,
  keywordScopeAllows,
} from './keywords';

const APP = 'org.mozilla.fenix';

function keywordFlow(
  id: string,
  keywords: string,
  scanScope = 'browsers_only',
  extra: Record<string, string> = {},
): Flow {
  return create(FlowSchema, {
    id,
    enabled: true,
    title: id,
    explanation: create(ExplanationSchema, { headline: `${id} hit.` }),
    selects: [
      create(SelectorRefSchema, {
        extensionId: 'lockin.builtin.keyword',
        kind: 'keyword',
        key: keywords.split('|')[0] ?? keywords,
        params: { keywords, scanScope, ...extra },
      }),
    ],
  });
}

describe('keywordMatches', () => {
  it('keeps embedded substrings, including in names', () => {
    for (const text of ['MyEcchi', 'Vecchio', 'pornography']) {
      expect(keywordMatches(text, 'ecchi|porn')).toBe(true);
    }
  });

  it('projects only eligible selectors and gives strict matches precedence', () => {
    const smart = keywordFlow('filter', 'Ecchi|ecchi', 'browsers_only', {
      browserEnforcement: 'smart_filter',
    });
    const unknown = keywordFlow('unknown', 'ecchi', 'browsers_only', {
      browserEnforcement: 'smart',
    });
    const strict = keywordFlow('legacy', 'porn');
    const disabled = keywordFlow('disabled', 'ecchi');
    disabled.enabled = false;
    const passive = keywordFlow('passive', 'ecchi');
    passive.respond = create(ResponseLadderSchema, { steps: [create(ResponseStepSchema)] });
    const other = keywordFlow('other', 'ecchi', 'selected_packages_only', {
      scanPackages: 'other',
    });
    const flows = [smart, unknown, strict, disabled, passive, other];
    expect(browserKeywordRules(flows, APP)).toEqual([
      { flowId: 'unknown', terms: ['ecchi'], smart: false },
      { flowId: 'legacy', terms: ['porn'], smart: false },
      { flowId: 'filter', terms: ['ecchi'], smart: true },
    ]);
    expect(decideKeyword(flows, 'myecchi', APP)).toMatchObject({ flowId: 'unknown' });
    const preview = keywordFlow('preview', 'ecchi');
    for (const selector of preview.selects) delete selector.params.keywords;
    expect(decideKeyword([preview], 'myecchi', APP)).toEqual({ kind: 'allow' });
  });

  it('matches case-insensitive substrings on pipe-split terms', () => {
    expect(keywordMatches('Buy Casino chips', 'casino|poker')).toBe(true);
    expect(keywordMatches('CASINO night', 'casino')).toBe(true);
    expect(keywordMatches('safe page', 'casino|poker')).toBe(false);
    expect(keywordMatches('poker face', '  poker  ')).toBe(true);
  });
});

describe('keywordScopeAllows', () => {
  it('honors browsers_only, exempt, and selected packages', () => {
    expect(keywordScopeAllows({ scanScope: 'browsers_only' }, APP)).toBe(true);
    expect(keywordScopeAllows({ scanScope: 'browsers_only' }, '')).toBe(false);
    expect(
      keywordScopeAllows(
        { scanScope: 'all_except_exempt', exemptPackages: `${APP},com.other` },
        APP,
      ),
    ).toBe(false);
    expect(
      keywordScopeAllows({ scanScope: 'all_except_exempt', exemptPackages: 'com.other' }, APP),
    ).toBe(true);
    expect(
      keywordScopeAllows(
        { scanScope: 'selected_packages_only', scanPackages: `com.other,${APP}` },
        APP,
      ),
    ).toBe(true);
    expect(
      keywordScopeAllows({ scanScope: 'selected_packages_only', scanPackages: 'com.other' }, APP),
    ).toBe(false);
  });
});

describe('decideKeyword', () => {
  it('blocks when URL or body text hits an in-scope keyword', () => {
    const flow = keywordFlow('kw', 'casino|gambling');
    expect(decideKeyword([flow], keywordHaystack('https://x.test/casino'), APP).kind).toBe('block');
    expect(
      decideKeyword([flow], keywordHaystack('https://x.test/', 'Home', 'Gambling tips'), APP).kind,
    ).toBe('block');
    expect(decideKeyword([flow], keywordHaystack('https://x.test/ok'), APP).kind).toBe('allow');
  });

  it('skips selected_packages_only when this browser is not listed', () => {
    const flow = keywordFlow('kw', 'casino', 'selected_packages_only', {
      scanPackages: 'com.android.chrome',
    });
    expect(decideKeyword([flow], keywordHaystack('https://x.test/casino'), APP).kind).toBe('allow');
  });

  it('ignores a keyword buried in a sign-in code', () => {
    const flow = keywordFlow('kw', 'nsfw');
    const run = 'a1b2c3d4e5f6g7h8';
    const digits = '1234567890'.repeat(3);
    const code = `${run}-nsfwabc-${digits}`;
    const state = '0123456789abcdef'.repeat(3);
    const url = `https://mail.example/mail/#code=${code}&state=${state}`;
    expect(keywordHaystack(url).toLowerCase()).not.toContain('nsfw');
    expect(decideKeyword([flow], keywordHaystack(url), APP).kind).toBe('allow');
  });

  it('still blocks keywords in paths, hosts, short queries, and hash routes', () => {
    const flow = keywordFlow('kw', 'nsfw|porn');
    const urls = [
      'https://x.test/nsfw',
      'https://x.test/nsfwcam',
      'https://pornhub.example/',
      'https://x.test/?q=nsfw',
      'https://x.test/?q=nsfwverylonguninterruptedsearch',
      'https://x.test/#search/nsfwverylonguninterruptedsearch',
      'https://x.test/?code=nsfw',
      'https://x.test/#/videos/nsfw',
      'https://x.test/this-page-is-about-nsfw-today',
    ];
    for (const url of urls) {
      expect(decideKeyword([flow], keywordHaystack(url), APP).kind).toBe('block');
    }
  });

  it('still blocks a keyword in page text when the address is clean', () => {
    const flow = keywordFlow('kw', 'nsfw');
    expect(
      decideKeyword([flow], keywordHaystack('https://x.test/ok', 'Inbox', 'nsfwvideo'), APP).kind,
    ).toBe('block');
  });

  it('shows the rule sentence instead of the editor placeholder', () => {
    const flow = create(FlowSchema, {
      id: 'kw',
      enabled: true,
      title: 'Keywords',
      summary: 'Closes Browsers, 10 keywords always.',
      explanation: create(ExplanationSchema, {
        headline: 'Pick an app for this rule.',
        detail: 'close',
      }),
      selects: [
        create(SelectorRefSchema, {
          extensionId: 'lockin.builtin.keyword',
          kind: 'keyword',
          key: 'nsfw',
          params: { keywords: 'nsfw', scanScope: 'browsers_only' },
        }),
      ],
      respond: create(ResponseLadderSchema, {
        steps: [
          create(ResponseStepSchema, {
            fromAttempt: 1,
            action: { case: 'block', value: create(BlockActionSchema, {}) },
            explanation: create(ExplanationSchema, {
              headline: 'Pick an app for this rule.',
              detail: 'close',
            }),
          }),
        ],
      }),
    });
    expect(decideKeyword([flow], keywordHaystack('https://x.test/nsfw'), APP)).toMatchObject({
      kind: 'block',
      headline: 'Closes Browsers, 10 keywords always.',
      detail: '',
    });
  });
});
