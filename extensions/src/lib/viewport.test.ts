import { create } from '@bufbuild/protobuf';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { ViewportCaptureRequestSchema } from '../gen/lockin/browser/v1/wire_pb';
import { captureViewport, isBrowserUiUrl, viewportCaptureSupported } from './viewport';

afterEach(() => {
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

describe('viewportCaptureSupported', () => {
  it('is true when tabs.captureVisibleTab exists', () => {
    vi.stubGlobal('browser', {
      tabs: { captureVisibleTab: vi.fn() },
    });
    expect(viewportCaptureSupported()).toBe(true);
  });

  it('is false when the API is missing', () => {
    vi.stubGlobal('browser', { tabs: {} });
    expect(viewportCaptureSupported()).toBe(false);
  });
});

describe('captureViewport', () => {
  it('fails closed when captureVisibleTab is unavailable', async () => {
    vi.stubGlobal('browser', { tabs: {} });
    const result = await captureViewport(create(ViewportCaptureRequestSchema, {}));
    expect(result.ok).toBe(false);
    expect(result.error).toContain('unavailable');
  });

  it('returns jpeg bytes from a data URL capture', async () => {
    // 1x1 white JPEG
    const jpegB64 =
      '/9j/4AAQSkZJRgABAQAAAQABAAD/2wBDAAgGBgcGBQgHBwcJCQgKDBQNDAsLDBkSEw8UHRofHh0aHBwgJC4nICIsIxwcKDcpLDAxNDQ0Hyc5PTgyPC4zNDL/2wBDAQkJCQwLDBgNDRgyIRwhMjIyMjIyMjIyMjIyMjIyMjIyMjIyMjIyMjIyMjIyMjIyMjIyMjIyMjIyMjIyMjIyMjL/wAARCAABAAEDASIAAhEBAxEB/8QAFQABAQAAAAAAAAAAAAAAAAAAAAn/xAAUEAEAAAAAAAAAAAAAAAAAAAAA/8QAFQEBAQAAAAAAAAAAAAAAAAAAAAX/xAAUEQEAAAAAAAAAAAAAAAAAAAAA/9oADAMBAAIQAxAAAAGfAP/EABQQAQAAAAAAAAAAAAAAAAAAAAD/2gAIAQEAAQUCf//EABQRAQAAAAAAAAAAAAAAAAAAAAD/2gAIAQMBAT8Bf//EABQRAQAAAAAAAAAAAAAAAAAAAAD/2gAIAQIBAT8Bf//Z';
    const captureVisibleTab = vi.fn().mockResolvedValue(`data:image/jpeg;base64,${jpegB64}`);
    vi.stubGlobal('browser', {
      tabs: {
        captureVisibleTab,
        query: vi.fn().mockResolvedValue([{ id: 1, windowId: 1, incognito: false }]),
        get: vi.fn(),
      },
      extension: { isAllowedIncognitoAccess: vi.fn().mockResolvedValue(true) },
    });
    // Avoid OffscreenCanvas path in node.
    vi.stubGlobal('createImageBitmap', undefined);

    const result = await captureViewport(
      create(ViewportCaptureRequestSchema, { jpegQuality: 70, maxEdgePx: 1280 }),
    );
    expect(result.ok).toBe(true);
    expect(result.mime).toBe('image/jpeg');
    expect(result.jpegBytes.length).toBeGreaterThan(0);
    expect(captureVisibleTab).toHaveBeenCalled();
  });

  it('treats Chromium and Firefox internal browser UI schemes as browser UI', () => {
    expect(isBrowserUiUrl('chrome://settings')).toBe(true);
    expect(isBrowserUiUrl('brave://settings')).toBe(true);
    expect(isBrowserUiUrl('vivaldi://settings')).toBe(true);
    expect(isBrowserUiUrl('edge://settings')).toBe(true);
    expect(isBrowserUiUrl('chrome-extension://abc/options.html')).toBe(true);
    expect(isBrowserUiUrl('moz-extension://abc/options.html')).toBe(true);
    expect(isBrowserUiUrl('about:preferences')).toBe(true);
    expect(isBrowserUiUrl('about:reader?url=https://example.com')).toBe(false);
    expect(isBrowserUiUrl('https://youtube.com')).toBe(false);
  });
});
