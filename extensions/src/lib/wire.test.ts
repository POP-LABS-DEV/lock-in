import { create, fromBinary, toBinary, toJson } from '@bufbuild/protobuf';
import { describe, expect, it } from 'vitest';
import {
  ActionStatusReportSchema,
  CapabilityReportSchema,
  ExtensionToHostSchema,
  HostToExtensionSchema,
  ScreenBlockResultSchema,
  ViewportCaptureResultSchema,
} from '../gen/lockin/browser/v1/wire_pb';
import { hostWelcome } from './connection';
import {
  actionStatusReportMessage,
  blockedPageUrl,
  capabilityReportMessage,
  contentMayNavigateTo,
  decodeNative,
  decodeSocket,
  encodeNative,
  encodeSocket,
  pageCheckMessage,
  reconnectDelayMs,
  screenBlockRequestMessage,
  screenBlockResultMessage,
  usageMessage,
  viewportCaptureResultMessage,
} from './wire';

describe('wire', () => {
  it('speaks proto JSON to the native host and bytes on the socket', () => {
    const page = pageCheckMessage('https://reddit.com/r/all', 3, 'page-1');
    expect(encodeNative(page)).toMatchObject({
      requestId: 'page-1',
      pageCheck: { url: 'https://reddit.com/r/all', tabId: 3, topFrame: true },
    });
    const outbound = fromBinary(ExtensionToHostSchema, encodeSocket(page));
    expect(outbound.kind.case).toBe('pageCheck');

    const welcome = hostWelcome('device-1', 30);
    expect(decodeNative(toJson(HostToExtensionSchema, welcome))?.kind.case).toBe('welcome');
    expect(decodeSocket(toBinary(HostToExtensionSchema, welcome))?.requestId).toBe('hello');
    expect(decodeNative({ pageCheck: { url: 'https://reddit.com/' } })).toBeNull();
    expect(decodeSocket(new Uint8Array([0xff]))).toBeNull();
  });

  it('caps reconnect backoff at 30s', () => {
    expect(reconnectDelayMs(0)).toBe(1000);
    expect(reconnectDelayMs(2)).toBe(4000);
    expect(reconnectDelayMs(8)).toBe(30000);
    expect(reconnectDelayMs(20)).toBe(30000);
  });

  it('marks keyword blocked pages so recheck cannot bounce back', () => {
    const url = blockedPageUrl(
      'https://ext.example/blocked.html',
      {
        shouldBlock: true,
        flowId: 'kw',
        headline: 'nope',
        detail: '',
        cause: 'keyword',
        ruleTitle: 'Keyword Guard',
        instead: 'Step away from search.',
        endsAtUnixMs: 1_765_000_000_000,
      },
      'https://www.google.com/search?q=casino',
    );
    const parsed = new URL(url);
    expect(parsed.searchParams.get('cause')).toBe('keyword');
    expect(parsed.searchParams.get('host')).toBe('google.com');
    expect(parsed.searchParams.get('rule')).toBe('Keyword Guard');
    expect(parsed.searchParams.get('instead')).toBe('Step away from search.');
    expect(parsed.searchParams.get('endsAt')).toBe('1765000000000');
    expect(parsed.searchParams.get('url')).toBe('https://www.google.com/search?q=casino');
  });

  it('marks screen blocked pages so URL-only recheck cannot reopen the captured page', () => {
    const url = blockedPageUrl(
      'moz-extension://lockin/blocked.html',
      {
        shouldBlock: true,
        flowId: 'screen-flow',
        headline: 'Blocked',
        detail: '',
        cause: 'screen',
      },
      'https://example.com/page',
    );
    expect(new URL(url).searchParams.get('cause')).toBe('screen');
  });

  it('lets the page open the Firefox block screen and not a Chromium extension url', () => {
    expect(contentMayNavigateTo('moz-extension://lockin/blocked.html')).toBe(true);
    expect(contentMayNavigateTo('https://example.com/away')).toBe(true);
    expect(contentMayNavigateTo('chrome-extension://abc/blocked.html')).toBe(false);
    expect(contentMayNavigateTo('edge-extension://abc/blocked.html')).toBe(false);
    expect(contentMayNavigateTo('javascript:alert(1)')).toBe(false);
    expect(contentMayNavigateTo('data:text/html,hi')).toBe(false);
    expect(contentMayNavigateTo('')).toBe(false);
  });

  it('encodes viewport capture results for the host', () => {
    const msg = viewportCaptureResultMessage(
      'viewport-1',
      create(ViewportCaptureResultSchema, {
        ok: true,
        mime: 'image/jpeg',
        width: 10,
        height: 20,
        jpegBytes: new Uint8Array([1, 2, 3]),
      }),
    );
    expect(msg.requestId).toBe('viewport-1');
    expect(msg.kind.case).toBe('viewportCaptureResult');
    if (msg.kind.case === 'viewportCaptureResult') {
      expect(msg.kind.value.width).toBe(10);
      expect(msg.kind.value.jpegBytes.length).toBe(3);
    }
  });

  it('correlates screen-block redirects to the viewport capture and reports success', () => {
    const request = screenBlockRequestMessage(
      'screen-block-1',
      'viewport-1',
      'flow-1',
      'Blocked',
      'Screen check matched.',
    );
    expect(request.kind.case).toBe('screenBlock');
    if (request.kind.case === 'screenBlock') {
      expect(request.kind.value.viewportRequestId).toBe('viewport-1');
    }

    const result = screenBlockResultMessage(
      'screen-block-1',
      create(ScreenBlockResultSchema, { redirected: true, reason: 'redirected' }),
    );
    expect(result.requestId).toBe('screen-block-1');
    expect(result.kind.case).toBe('screenBlockResult');
  });

  it('encodes capabilityReport with all fields', () => {
    const report = create(CapabilityReportSchema, {
      extensionVersion: '1.2.3',
      privateBrowsingSupported: true,
      privateBrowsingGranted: false,
      dnrSupported: true,
      dnrWithHostAccess: true,
      offscreenDocuments: false,
      unsupportedActions: ['action-1'],
    });
    const msg = capabilityReportMessage(report);
    expect(msg.requestId).toBe('capability-report');
    expect(msg.kind.case).toBe('capabilityReport');
    if (msg.kind.case === 'capabilityReport') {
      expect(msg.kind.value.extensionVersion).toBe('1.2.3');
      expect(msg.kind.value.privateBrowsingSupported).toBe(true);
      expect(msg.kind.value.unsupportedActions).toEqual(['action-1']);
    }

    const encoded = encodeNative(msg);
    expect(encoded).toMatchObject({
      requestId: 'capability-report',
      capabilityReport: {
        extensionVersion: '1.2.3',
        privateBrowsingSupported: true,
        dnrSupported: true,
        dnrWithHostAccess: true,
        unsupportedActions: ['action-1'],
      },
    });
  });

  it('encodes actionStatusReport with supported and error', () => {
    const report = create(ActionStatusReportSchema, {
      actionId: 'action-42',
      supported: false,
      error: 'selector not found',
    });
    const msg = actionStatusReportMessage(report);
    expect(msg.requestId).toBe('action-status');
    expect(msg.kind.case).toBe('actionStatus');
    if (msg.kind.case === 'actionStatus') {
      expect(msg.kind.value.actionId).toBe('action-42');
      expect(msg.kind.value.supported).toBe(false);
      expect(msg.kind.value.error).toBe('selector not found');
    }

    const encoded = encodeNative(msg);
    expect(encoded).toMatchObject({
      requestId: 'action-status',
      actionStatus: { actionId: 'action-42', error: 'selector not found' },
    });
  });

  it('usageMessage includes isPrivate flag', () => {
    const msg = usageMessage('example.com', '/path', 1000, 1234567890000, true);
    expect(msg.kind.case).toBe('usage');
    if (msg.kind.case === 'usage') {
      expect(msg.kind.value.isPrivate).toBe(true);
    }

    const encoded = encodeNative(msg);
    expect(encoded).toMatchObject({
      requestId: 'usage',
      usage: {
        host: 'example.com',
        path: '/path',
        foregroundMs: '1000',
        atUnixMs: '1234567890000',
        isPrivate: true,
      },
    });
  });
});
