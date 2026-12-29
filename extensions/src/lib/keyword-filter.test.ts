// @vitest-environment happy-dom
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { KeywordFilter } from './keyword-filter';
import { KEYWORD_TEXT_CAP } from './keywords';

const smart = { flowId: 'filter', terms: ['ecchi', 'porn'], smart: true };
const strict = { ...smart, flowId: 'strict', smart: false };
const chip =
  '<header>To: <span email="synthetic" role="button">V<span>ec</span>chio</span></header>';
const card = (title: string) =>
  `<article><a href="/open">${title}</a><video autoplay></video><button>Play</button></article>`;
const feed = (...titles: string[]) => `<main role="feed">${titles.map(card).join('')}</main>`;
let filter: KeywordFilter;

function scan(html: string, rules = [smart], url = 'https://example.test/') {
  document.body.innerHTML = html;
  return filter.scan(rules, url, []);
}

beforeEach(() => {
  document.title = '';
  filter = new KeywordFilter(document);
});

describe('synthetic keyword pages', () => {
  it('isolates a recipient, but never ignores a second match in an open message', () => {
    expect(scan(`${chip}<main>Meeting</main>`).kind).toBe('hide');
    expect(document.querySelector<HTMLElement>('[email]')?.style.display).toBe('none');
    expect(scan(`<article>${chip}<p>Meeting</p></article>`).kind).toBe('hide');
    expect(scan(`<article>${chip}<p>Vecchio</p></article><article>clean</article>`).kind).toBe(
      'block',
    );
    expect(scan(`${chip}<main>my<b>ec</b>chi</main>`).kind).toBe('block');
    expect(scan(chip, [smart, strict])).toMatchObject({ kind: 'block', flowId: 'strict' });
  });

  it('blocks primary, ambiguous, search and active playback hits', () => {
    for (const html of [
      '<article>pornography</article>',
      '<span>ecchi</span>',
      '<div><div>safe</div><div>ecchi</div></div>',
      '<input type="search" value="myecchi">',
      '<h1>ecchi</h1><video autoplay></video>',
      '<video autoplay aria-label="myecchi"></video>',
      '<article><p>ecchi</p><button>Share</button></article><article>clean</article>',
      '<main><span email="synthetic">Vecchio</span></main>',
    ]) {
      expect(scan(html).kind, html).toBe('block');
    }
    expect(scan(chip, [smart], 'https://example.test/?q=porn')).toMatchObject({
      kind: 'block',
      source: 'url',
    });
    document.title = 'ecchi';
    expect(scan(chip)).toMatchObject({ kind: 'block', source: 'title' });
  });

  it('hides complete independent units without a pack', () => {
    for (const html of [
      '<table role="grid"><tbody><tr><td><a href="/">ecchi</a></td><td>preview</td></tr><tr><td>clean</td></tr></tbody></table>',
      '<div role="log"><div role="listitem">myecchi</div><div role="listitem">clean</div></div>',
      '<ol><li><a href="/">pornography</a></li><li><a href="/">clean</a></li></ol>',
      '<section><article>ecchi<button>Reply</button></article><article>clean<button>Reply</button></article></section>',
    ]) {
      expect(scan(html).kind, html).toBe('hide');
      expect(document.querySelector('[inert]')?.textContent).toContain(
        html.includes('porn') ? 'pornography' : 'ecchi',
      );
    }
  });

  it('contains media, links and actions, counts distinct items and escalates dominant feeds', () => {
    const pause = vi.spyOn(HTMLMediaElement.prototype, 'pause');
    expect(scan(feed('my<b>ec</b>chi ecchi pornography', 'clean', 'clean')).kind).toBe('hide');
    expect(document.querySelector('video')?.closest('[inert]')).toBe(
      document.querySelector('article'),
    );
    expect(pause).toHaveBeenCalled();
    pause.mockRestore();
    expect(scan(feed('ecchi', 'porn', 'clean', 'clean', 'clean')).kind).toBe('hide');
    expect(scan(feed('ecchi', 'porn', 'clean', 'clean')).kind).toBe('block');
    expect(scan(feed('ecchi', 'porn', 'clean')).kind).toBe('block');
    expect(scan(feed('ecchi', 'ecchi')).kind).toBe('block');
  });

  it('fails closed on external media, failed concealment or unexplained rendered hits', () => {
    expect(scan(feed('ecchi<embed>', 'clean')).kind).toBe('block');
    expect(
      scan(
        `${feed('<span id="label">ecchi</span>', 'clean')}<video aria-labelledby="label"></video>`,
      ).kind,
    ).toBe('block');
    expect(scan(feed('ecchi<button aria-controls="player">Play</button>', 'clean')).kind).toBe(
      'block',
    );
    const hide = vi
      .spyOn(CSSStyleDeclaration.prototype, 'setProperty')
      .mockImplementation(() => {});
    expect(scan(feed('ecchi', 'clean')).kind).toBe('block');
    hide.mockRestore();
    const text = vi.spyOn(document.body, 'innerText', 'get').mockReturnValue('pornography');
    expect(scan('<main>clean</main>').kind).toBe('block');
    text.mockRestore();
  });

  it('uses a scoped card boundary when supplied, never just a text span', () => {
    const html =
      '<section><div class="card"><a href="/">ecchi</a><button>Open</button></div><div class="card"><a href="/">clean</a></div></section>';
    expect(scan(html).kind).toBe('block');
    expect(filter.scan([smart], location.href, ['.card']).kind).toBe('hide');
    expect(document.querySelector('.card')?.hasAttribute('inert')).toBe(true);
    expect(filter.scan([smart], location.href, []).kind).toBe('block');
  });

  it('keeps inline runs across chunk boundaries and scans beyond the first sample', () => {
    const prefix = 'a'.repeat(KEYWORD_TEXT_CAP - 2);
    expect(scan(`${prefix}ec<i>chi</i>`).kind).toBe('block');
    expect(scan(`${prefix}aaa${feed('porn', 'clean')}`).kind).toBe('hide');
    expect(scan('<div>ec</div><div>chi</div>').kind).toBe('allow');
    expect(scan('<div style="display:none">ecchi</div>').kind).toBe('allow');
  });

  it('scans keywords inside open shadow roots', () => {
    document.body.innerHTML = '<div id="host"></div>';
    const host = document.getElementById('host');
    const shadow = host?.attachShadow({ mode: 'open' });
    if (shadow) shadow.innerHTML = '<article>ecchi</article>';
    expect(filter.scan([strict], 'https://example.test/', []).kind).toBe('block');
  });
});
