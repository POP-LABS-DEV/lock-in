import { create } from '@bufbuild/protobuf';
import {
  type ViewportCaptureRequest,
  type ViewportCaptureResult,
  ViewportCaptureResultSchema,
} from '../gen/lockin/browser/v1/wire_pb';
import { isPrivateBrowsingGranted } from './private-browsing';

export const VIEWPORT_DEFAULT_MAX_EDGE = 1280;
export const VIEWPORT_DEFAULT_QUALITY = 70;

export function viewportCaptureSupported(): boolean {
  return typeof browser.tabs?.captureVisibleTab === 'function';
}

/** Captures the visible tab as a JPEG for on-device screen-watch. */
export async function captureViewport(
  request: ViewportCaptureRequest,
  onTarget?: (target: { tabId: number; url: string }) => void,
): Promise<ViewportCaptureResult> {
  if (!viewportCaptureSupported()) {
    return fail('captureVisibleTab unavailable');
  }
  const quality =
    request.jpegQuality > 0 && request.jpegQuality <= 100
      ? request.jpegQuality
      : VIEWPORT_DEFAULT_QUALITY;
  const maxEdge = request.maxEdgePx > 0 ? request.maxEdgePx : VIEWPORT_DEFAULT_MAX_EDGE;

  let stage = 'active_tab';
  try {
    const tab = await activeTab(request.tabHint);
    if (!tab) return browserUi('no_active_tab');
    if (isBrowserUiUrl(tab.url)) return browserUi('internal_page');
    if (tab.url?.startsWith(browser.runtime.getURL('/blocked.html'))) {
      return browserUi('lockin_block_page');
    }
    if (tab?.id !== undefined && typeof tab.url === 'string') {
      onTarget?.({ tabId: tab.id, url: tab.url });
    }
    if (tab?.incognito) {
      const granted = await isPrivateBrowsingGranted();
      if (!granted) return fail('private browsing not granted');
    }
    const windowId = tab?.windowId;
    stage = 'capture_visible_tab';
    const dataUrl =
      typeof windowId === 'number'
        ? await browser.tabs.captureVisibleTab(windowId, { format: 'jpeg', quality })
        : await browser.tabs.captureVisibleTab({ format: 'jpeg', quality });
    const jpeg = dataUrlToBytes(dataUrl);
    if (!jpeg) return fail('empty capture');
    stage = 'decode_dimensions';
    const sized = await maybeDownscale(jpeg, maxEdge);
    return create(ViewportCaptureResultSchema, {
      ok: true,
      mime: 'image/jpeg',
      width: sized.width,
      height: sized.height,
      jpegBytes: sized.bytes,
      error: '',
    });
  } catch (error) {
    const message = error instanceof Error ? error.message : 'capture failed';
    const bounded = message.slice(0, 120).replace(/\s+/g, '_');
    return fail(`${stage}:${bounded || 'unknown_error'}`);
  }
}

async function activeTab(tabHint: number): Promise<Browser.tabs.Tab | undefined> {
  if (tabHint > 0) {
    try {
      return await browser.tabs.get(tabHint);
    } catch {
      /* fall through */
    }
  }
  const tabs = await browser.tabs.query({ active: true, currentWindow: true });
  return tabs[0];
}

function dataUrlToBytes(dataUrl: string): Uint8Array | null {
  const match = /^data:image\/jpeg;base64,(.+)$/i.exec(dataUrl);
  if (!match?.[1]) return null;
  const binary = atob(match[1]);
  const bytes = new Uint8Array(binary.length);
  for (let i = 0; i < binary.length; i += 1) bytes[i] = binary.charCodeAt(i);
  return bytes;
}

export function isBrowserUiUrl(url: string | undefined): boolean {
  if (!url) return false;
  if (/^(chrome|brave|vivaldi|edge|opera|chrome-extension|moz-extension):\/\//i.test(url)) {
    return true;
  }
  if (!/^about:/i.test(url)) return false;
  // Reader mode contains the underlying web page. Error pages should still go
  // through screen checking, while Firefox's own settings/start pages have no
  // active web content to classify.
  return !/^about:(reader|neterror|certerror)(?:[/?#]|$)/i.test(url);
}

async function maybeDownscale(
  jpeg: Uint8Array,
  maxEdge: number,
): Promise<{ bytes: Uint8Array; width: number; height: number }> {
  if (typeof createImageBitmap !== 'function' || typeof OffscreenCanvas === 'undefined') {
    return { bytes: jpeg, width: 0, height: 0 };
  }
  const copy = new Uint8Array(jpeg.byteLength);
  copy.set(jpeg);
  const blob = new Blob([copy], { type: 'image/jpeg' });
  const bitmap = await createImageBitmap(blob);
  try {
    const longEdge = Math.max(bitmap.width, bitmap.height);
    if (longEdge <= maxEdge) {
      return { bytes: jpeg, width: bitmap.width, height: bitmap.height };
    }
    const scale = maxEdge / longEdge;
    const width = Math.max(1, Math.round(bitmap.width * scale));
    const height = Math.max(1, Math.round(bitmap.height * scale));
    const canvas = new OffscreenCanvas(width, height);
    const ctx = canvas.getContext('2d');
    if (!ctx) return { bytes: jpeg, width: bitmap.width, height: bitmap.height };
    ctx.drawImage(bitmap, 0, 0, width, height);
    const out = await canvas.convertToBlob({ type: 'image/jpeg', quality: 0.7 });
    const buffer = new Uint8Array(await out.arrayBuffer());
    return { bytes: buffer, width, height };
  } finally {
    bitmap.close();
  }
}

function fail(error: string): ViewportCaptureResult {
  return create(ViewportCaptureResultSchema, {
    ok: false,
    mime: '',
    width: 0,
    height: 0,
    jpegBytes: new Uint8Array(),
    error,
  });
}

function browserUi(reason: string): ViewportCaptureResult {
  return create(ViewportCaptureResultSchema, {
    ok: false,
    mime: '',
    width: 0,
    height: 0,
    jpegBytes: new Uint8Array(),
    error: `surface:browser_ui:${reason}`,
  });
}
