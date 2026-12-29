import { KEYWORD_TEXT_CAP, type KeywordRule, keywordUrlText } from './keywords';

export type KeywordSource = 'url' | 'title' | 'search' | 'body' | 'media';
export type KeywordBlock = { kind: 'block'; flowId: string; source: KeywordSource };
export type Hit = { start: Text; end: Text; flowId: string };

/** Each start offset belongs to exactly one chunk, including overlapping hits. */
function* offsets(text: string, term: string) {
  for (let base = 0; base < text.length; base += KEYWORD_TEXT_CAP) {
    const chunk = text.slice(base, base + KEYWORD_TEXT_CAP + term.length - 1);
    for (
      let i = chunk.indexOf(term);
      i >= 0 && i < KEYWORD_TEXT_CAP;
      i = chunk.indexOf(term, i + 1)
    ) {
      yield base + i;
    }
  }
}

function rendered(el: HTMLElement) {
  // biome-ignore lint/performance/useDomNodeTextContent: parity with the original visible-text scanner
  return el.innerText.toLowerCase();
}

function queryAllDeep<T extends Element>(root: ParentNode, selector: string): T[] {
  const found = [...root.querySelectorAll<T>(selector)];
  for (const el of root.querySelectorAll('*')) {
    if (el.shadowRoot) found.push(...queryAllDeep<T>(el.shadowRoot, selector));
  }
  return found;
}

function renderedDeep(root: HTMLElement): string {
  const parts: string[] = [rendered(root)];
  const stack: ParentNode[] = [root];
  while (stack.length > 0) {
    const current = stack.pop();
    if (!current) continue;
    for (const el of current.querySelectorAll('*')) {
      if (!el.shadowRoot) continue;
      for (const child of el.shadowRoot.children) {
        if (child instanceof HTMLElement) parts.push(rendered(child));
      }
      stack.push(el.shadowRoot);
    }
  }
  return parts.join(' ');
}

function primarySources(doc: Document, url: string): [KeywordSource, string][] {
  const sources: [KeywordSource, string][] = [
    ['url', keywordUrlText(url).toLowerCase()],
    ['title', doc.title.toLowerCase()],
  ];
  for (const el of queryAllDeep<HTMLElement>(
    doc,
    'input[type="search"],[role="searchbox"],:is([role="search"],search) :is(input,textarea),:is(input,textarea):is([name="q"],[name="query"],[name="search"],[name="search_query"])',
  )) {
    if (el instanceof HTMLInputElement && (el.type === 'hidden' || el.type === 'password'))
      continue;
    const value =
      el instanceof HTMLInputElement || el instanceof HTMLTextAreaElement ? el.value : rendered(el);
    if (value) sources.push(['search', value.toLowerCase()]);
  }
  for (const media of queryAllDeep<HTMLMediaElement>(doc, 'video,audio')) {
    if (media.paused && !media.autoplay) continue;
    for (const attr of ['title', 'aria-label']) {
      const label = media.getAttribute(attr);
      if (label) sources.push(['media', label.toLowerCase()]);
    }
    for (const id of media.getAttribute('aria-labelledby')?.split(/\s+/) ?? []) {
      const title = doc.getElementById(id);
      if (title) sources.push(['media', rendered(title)]);
    }
  }
  return sources;
}

/** Cheap native preflight for clean pages. Index only terms actually present.
 * A rendered hit with no corresponding span (CSS, whitespace, etc.) is unsafe. */
export function locateKeywords(
  doc: Document,
  url: string,
  rules: KeywordRule[],
  verify = false,
): KeywordBlock | { kind: 'items'; hits: Hit[] } | { kind: 'allow' } {
  const sources = primarySources(doc, url);
  const body = doc.body ? renderedDeep(doc.body) : '';
  const terms = new Map<string, string>();
  for (const { flowId, smart, terms: words } of rules) {
    for (const [source, value] of sources) {
      if (words.some((word) => value.includes(word))) return { kind: 'block', source, flowId };
    }
    for (const word of words) {
      if (terms.has(word) && smart) continue;
      if (offsets(body, word).next().done) continue;
      if (!smart || verify) return { kind: 'block', source: 'body', flowId };
      terms.set(word, flowId);
    }
  }
  if (!terms.size) return { kind: 'allow' };
  const hits: Hit[] = [];
  const remaining = new Map<string, number>();
  for (const word of terms.keys()) {
    let count = 0;
    for (const _ of offsets(body, word)) count++;
    remaining.set(word, count);
  }
  const spans: { node: Text; end: number }[] = [];
  let run = '';
  const flush = () => {
    if (!run) return;
    for (const [word, flowId] of terms) {
      let start = 0;
      let end = 0;
      for (const pos of offsets(run, word)) {
        while ((spans[start]?.end ?? Infinity) <= pos) start++;
        while ((spans[end]?.end ?? Infinity) < pos + word.length) end++;
        const first = spans[start]?.node;
        const last = spans[end]?.node;
        if (!first || !last) continue;
        remaining.set(word, (remaining.get(word) ?? 0) - 1);
        const prev = hits.at(-1);
        if (first !== prev?.start || last !== prev.end)
          hits.push({ start: first, end: last, flowId });
      }
    }
    spans.length = 0;
    run = '';
  };
  function visit(node: Node) {
    if (node instanceof Text) {
      run += node.data.toLowerCase();
      spans.push({ node, end: run.length });
      return;
    }
    if (node instanceof ShadowRoot) {
      for (const child of node.childNodes) visit(child);
      return;
    }
    if (!(node instanceof Element) || node.matches('script,style,template,noscript')) return;
    const style = getComputedStyle(node);
    if (style.display === 'none') return;
    const boundary =
      !['inline', 'contents', ''].includes(style.display) ||
      node.matches('br,li,tr,article,[role="listitem"],[role="article"],[role="row"],[email]');
    if (boundary) flush();
    if (node.shadowRoot) visit(node.shadowRoot);
    for (const child of node.childNodes) {
      if (child instanceof Text && ['hidden', 'collapse'].includes(style.visibility)) continue;
      visit(child);
    }
    if (boundary) flush();
  }
  visit(doc.body);
  flush();
  for (const [word, flowId] of terms) {
    if (remaining.get(word) !== 0) return { kind: 'block', source: 'body', flowId };
  }
  return { kind: 'items', hits };
}
