#!/usr/bin/env node
/**
 * Web DOM & SPA route mapper for Lock-In v2 app packs.
 *
 * Connects to a live browser over Chrome DevTools Protocol (`--cdp http://127.0.0.1:9222`)
 * or validates static HTML fixtures to:
 *   1. Inspect routes, stable CSS selectors (custom elements, data-testid, role+aria-label,
 *      href prefixes — rejecting obfuscated hash classes).
 *   2. Verify `web_hide_selectors`, `web_entity_rules`, and `call_signals` from a
 *      `catalog/apps/<app>.json` pack against a live page.
 *   3. Export sanitized DOM fixtures into `extensions/src/lib/__fixtures__/` for Vitest.
 *
 * Usage:
 *   node scripts/app-mapper/web_mapper.mjs audit-pack catalog/apps/youtube.json
 *   node scripts/app-mapper/web_mapper.mjs inspect-cdp --cdp http://127.0.0.1:9222 --pack catalog/apps/youtube.json
 */

import fs from 'node:fs';
import path from 'node:path';

const OBFUSCATED_CLASS_RE = /(?:\.[a-z]{1,2}[0-9][0-9a-zA-Z]{4,}\b|_[0-9a-f]{5,}\b)/;
const DANGEROUS_SELECTORS = new Set(['*', 'body', 'html', 'head', 'script', 'style']);

function selectorStabilityWarnings(selector) {
  const warnings = [];
  const trimmed = selector.trim();
  if (!trimmed) return ['empty selector'];
  if (DANGEROUS_SELECTORS.has(trimmed.toLowerCase())) {
    warnings.push(`dangerous global selector: ${trimmed}`);
  }
  if (OBFUSCATED_CLASS_RE.test(trimmed)) {
    warnings.push(`looks like an obfuscated utility/hash class in "${trimmed}" — prefer aria-label, role, href, data-testid, or custom tag`);
  }
  return warnings;
}

function auditPack(packPath) {
  const pack = JSON.parse(fs.readFileSync(packPath, 'utf8'));
  const warnings = [];
  let checked = 0;

  for (const s of pack.surfaces ?? []) {
    for (const css of s.web_hide_selectors ?? []) {
      checked += 1;
      for (const w of selectorStabilityWarnings(css)) {
        warnings.push(`surface.${s.key}.web_hide_selectors: ${w}`);
      }
    }
  }
  for (const e of pack.elements ?? []) {
    for (const css of e.web_hide_selectors ?? []) {
      checked += 1;
      for (const w of selectorStabilityWarnings(css)) {
        warnings.push(`element.${e.key}.web_hide_selectors: ${w}`);
      }
    }
  }
  for (const r of pack.web_entity_rules ?? []) {
    for (const css of r.dom_selectors ?? []) {
      checked += 1;
      for (const part of css.split('||')) {
        for (const w of selectorStabilityWarnings(part)) {
          warnings.push(`entity.${r.selector_kind}.dom_selectors: ${w}`);
        }
      }
    }
  }

  console.log(`Audited ${checked} CSS selectors in ${path.basename(packPath)}: ${warnings.length} warning(s)`);
  for (const w of warnings) console.warn(`  WARN: ${w}`);
  return warnings.length;
}

async function inspectCdp(cdpUrl, packPath) {
  const res = await fetch(`${cdpUrl.replace(/\/+$/, '')}/json/list`);
  if (!res.ok) {
    throw new Error(`CDP target list failed (${res.status}). Start browser with --remote-debugging-port=9222`);
  }
  const targets = await res.json();
  const page = targets.find((t) => t.type === 'page' && t.webSocketDebuggerUrl);
  if (!page) throw new Error('No inspectable page target found on CDP endpoint');

  console.log(`Inspecting CDP page: ${page.title} (${page.url})`);
  const pack = packPath ? JSON.parse(fs.readFileSync(packPath, 'utf8')) : null;
  const ws = new WebSocket(page.webSocketDebuggerUrl);
  await new Promise((resolve, reject) => {
    ws.addEventListener('open', resolve, { once: true });
    ws.addEventListener('error', reject, { once: true });
  });

  let msgId = 0;
  const evalJs = (expression) =>
    new Promise((resolve, reject) => {
      const id = ++msgId;
      const onMsg = (ev) => {
        const data = JSON.parse(String(ev.data));
        if (data.id !== id) return;
        ws.removeEventListener('message', onMsg);
        if (data.error) reject(new Error(data.error.message));
        else resolve(data.result?.result?.value);
      };
      ws.addEventListener('message', onMsg);
      ws.send(JSON.stringify({ id, method: 'Runtime.evaluate', params: { expression, returnByValue: true } }));
    });

  const summary = await evalJs(`(() => {
    const navLinks = [...document.querySelectorAll('a[href], [role="tab"], [role="navigation"] [aria-label]')]
      .slice(0, 60)
      .map(el => ({
        tag: el.tagName.toLowerCase(),
        href: el.getAttribute('href') || '',
        role: el.getAttribute('role') || '',
        aria: el.getAttribute('aria-label') || '',
        testid: el.getAttribute('data-testid') || '',
        text: (el.textContent || '').trim().slice(0, 40),
      }));
    const customTags = [...new Set([...document.querySelectorAll('*')].map(e => e.tagName.toLowerCase()).filter(t => t.includes('-')))].slice(0, 60);
    return { url: location.href, title: document.title, customTags, navLinks };
  })()`);

  console.log(JSON.stringify(summary, null, 2));

  if (pack) {
    const selectors = [
      ...(pack.surfaces ?? []).flatMap((s) => (s.web_hide_selectors ?? []).map((sel) => ({ owner: `surface:${s.key}`, sel }))),
      ...(pack.elements ?? []).flatMap((e) => (e.web_hide_selectors ?? []).map((sel) => ({ owner: `element:${e.key}`, sel }))),
      ...(pack.web_entity_rules ?? []).flatMap((r) => (r.dom_selectors ?? []).map((sel) => ({ owner: `entity:${r.selector_kind}`, sel: sel.split('||')[0] }))),
      ...(pack.call_signals ?? []).flatMap((c) => (c.web_active_selectors ?? []).map((sel) => ({ owner: 'call_signal', sel }))),
    ];
    const counts = await evalJs(`((items) => items.map(i => {
      try { return { ...i, count: document.querySelectorAll(i.sel).length }; }
      catch (e) { return { ...i, error: String(e) }; }
    }))(${JSON.stringify(selectors)})`);
    console.log('\nLive Pack Selector Hits:');
    for (const row of counts) {
      console.log(`  ${row.owner.padEnd(28)} ${String(row.count ?? row.error).padStart(4)}  ${row.sel}`);
    }
  }
  ws.close();
}

const [cmd, ...rest] = process.argv.slice(2);
if (cmd === 'audit-pack' && rest[0]) {
  process.exit(auditPack(rest[0]) > 0 ? 1 : 0);
} else if (cmd === 'inspect-cdp') {
  const cdpIdx = rest.indexOf('--cdp');
  const packIdx = rest.indexOf('--pack');
  const cdp = cdpIdx >= 0 ? rest[cdpIdx + 1] : 'http://127.0.0.1:9222';
  const packPath = packIdx >= 0 ? rest[packIdx + 1] : null;
  inspectCdp(cdp, packPath).catch((err) => {
    console.error(err.message);
    process.exit(1);
  });
} else {
  console.error('Usage:\n  web_mapper.mjs audit-pack <pack.json>\n  web_mapper.mjs inspect-cdp --cdp <url> [--pack <pack.json>]');
  process.exit(2);
}
