import { create, toBinary } from '@bufbuild/protobuf';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { HostToExtensionSchema, PolicyPushSchema } from '../gen/lockin/browser/v1/wire_pb';
import {
  applyExtensionMessage,
  browserAppId,
  currentLink,
  desktopHello,
  detectCapabilities,
  helloFromPairingPage,
  hostWelcome,
  isAndroidFirefox,
  isPairingUrl,
  lastHello,
  loopbackSocket,
  receiveHost,
  resetLink,
  sendCapabilityReport,
  startupTransport,
} from './connection';

const pairingUrl = 'http://127.0.0.1:8796/pair?app_id=org.mozilla.firefox&pairing_token=abc';

vi.stubGlobal('browser', {
  runtime: {
    getManifest: () => ({ version: '1.2.3-test' }),
  },
  tabs: {
    captureVisibleTab: vi.fn(),
  },
  declarativeNetRequest: {
    updateDynamicRules: vi.fn(),
    getDynamicRules: vi.fn().mockResolvedValue([]),
  },
  offscreen: {
    createDocument: vi.fn(),
  },
  storage: {
    local: {
      get: vi.fn().mockResolvedValue({}),
      set: vi.fn().mockResolvedValue(undefined),
    },
  },
  extension: {
    isAllowedIncognitoAccess: vi.fn().mockResolvedValue(false),
  },
});

describe('extension link', () => {
  beforeEach(() => {
    resetLink();
  });

  it('stays missing until the host welcomes the hello', () => {
    const hello = helloFromPairingPage(pairingUrl, '1.2.3', 'Mozilla/5.0');
    expect(currentLink()).toBe('missing');
    expect(hello?.kind.case).toBe('hello');
    if (hello?.kind.case !== 'hello') return;
    expect(hello.kind.value.appId).toBe('org.mozilla.firefox');
    expect(hello.kind.value.extensionVersion).toBe('1.2.3');
    expect(hello.kind.value.userAgent).toBe('Mozilla/5.0');
    expect(hello.kind.value.pairingToken).toEqual(new TextEncoder().encode('abc'));
    expect(lastHello()).toBe(hello);

    expect(receiveHost(create(HostToExtensionSchema, { requestId: 'other' }))).toBe('missing');
    expect(receiveHost(hostWelcome('device-1', 30))).toBe('connected');
    expect(currentLink()).toBe('connected');
  });

  it('stays missing when the pairing page names no browser', () => {
    expect(helloFromPairingPage('http://127.0.0.1:8796/pair', '1')).toBeNull();
    expect(currentLink()).toBe('missing');
    expect(lastHello()).toBeNull();
    expect(helloFromPairingPage('not a url', '1')).toBeNull();
    expect(
      helloFromPairingPage(
        'http://127.0.0.1:8796/pair?app_id=org.mozilla.firefox&pairing_token=',
        '1',
      ),
    ).toBeNull();
  });

  it('reports the runtime message the background forwards', () => {
    expect(
      applyExtensionMessage({
        pairingUrl,
        version: '4',
        userAgent: '',
      }),
    ).toBe('missing');
    expect(lastHello()?.kind.case).toBe('hello');

    const welcome = hostWelcome('device-1', 15);
    expect(applyExtensionMessage({ host: toBinary(HostToExtensionSchema, welcome) })).toBe(
      'connected',
    );
    expect(applyExtensionMessage({ host: new Uint8Array([0xff, 0xff, 0xff, 0xff]) })).toBe(
      'missing',
    );
  });

  it('stays connected when the host pushes policy after welcome', () => {
    expect(receiveHost(hostWelcome('device-1', 30))).toBe('connected');
    const push = create(HostToExtensionSchema, {
      requestId: 'policy',
      kind: { case: 'policyPush', value: create(PolicyPushSchema, { revision: 2n }) },
    });
    expect(receiveHost(push)).toBe('connected');
    expect(currentLink()).toBe('connected');
  });

  it('names the desktop browser and only accepts a loopback socket', () => {
    const androidFirefox = 'Mozilla/5.0 (Android 15; Mobile) Gecko/162.0 Firefox/162.0';
    expect(isAndroidFirefox(androidFirefox)).toBe(true);
    expect(isAndroidFirefox('Mozilla/5.0 Firefox/120')).toBe(false);
    expect(browserAppId(androidFirefox)).toBe('org.mozilla.fenix');
    expect(browserAppId('Mozilla/5.0 Firefox/120')).toBe('firefox');
    expect(browserAppId('Mozilla/5.0 (X11; Linux x86_64) Zen/1.0 Firefox/130')).toBe('zen');
    expect(browserAppId('Mozilla/5.0 (X11; Linux x86_64) LibreWolf/128')).toBe('librewolf');
    expect(browserAppId('Mozilla/5.0 Vivaldi/6.9')).toBe('vivaldi-stable');
    expect(browserAppId('Mozilla/5.0 Chrome/128 Edg/128.0')).toBe('microsoft-edge');
    expect(browserAppId('Mozilla/5.0 Chrome/128 OPR/114.0')).toBe('opera');
    expect(startupTransport(androidFirefox)).toEqual({
      kind: 'socket',
      url: 'ws://127.0.0.1:8796/ext',
    });
    expect(startupTransport('Mozilla/5.0 Firefox/120')).toEqual({ kind: 'native' });
    expect(startupTransport(androidFirefox, 'ws://127.0.0.1:8796/ext')).toEqual({
      kind: 'socket',
      url: 'ws://127.0.0.1:8796/ext',
    });
    expect(desktopHello('0.2.0', 'Chrome')?.kind.case).toBe('hello');
    const phone =
      'http://127.0.0.1:8796/pair?app_id=org.mozilla.firefox&pairing_token=abc&socket=ws://127.0.0.1:8796/ext';
    expect(isPairingUrl(phone)).toBe(true);
    expect(loopbackSocket(phone)).toBe('ws://127.0.0.1:8796/ext');
    expect(
      loopbackSocket(
        'http://localhost:8796/pair?app_id=org.mozilla.firefox&pairing_token=abc&socket=ws://localhost:8796/ext',
      ),
    ).toBe('ws://localhost:8796/ext');
    expect(loopbackSocket('https://lockin.local/pair?socket=wss://127.0.0.1:8791')).toBeNull();
    expect(loopbackSocket('https://lockin.local/pair?socket=ws://evil.example:8791')).toBeNull();
    expect(
      loopbackSocket(
        'http://127.0.0.1:8796/pair?app_id=org.mozilla.firefox&pairing_token=abc&socket=ws://127.0.0.1:8791/ext',
      ),
    ).toBeNull();
  });

  it('rejects untrusted websites that only copy pairing query parameters', () => {
    const spoof = 'https://evil.example/?app_id=x&pairing_token=abc&socket=ws://127.0.0.1:8796/ext';
    expect(isPairingUrl(spoof)).toBe(false);
    expect(loopbackSocket(spoof)).toBeNull();
    expect(helloFromPairingPage(spoof, '1')).toBeNull();
    expect(isPairingUrl('https://lockin.local/pair?app_id=firefox&pairing_token=abc')).toBe(false);
    expect(isPairingUrl('http://127.0.0.1:8796/setup?app_id=x&pairing_token=abc')).toBe(false);
    expect(isPairingUrl('http://127.0.0.1:8797/pair?app_id=x&pairing_token=abc')).toBe(false);
    expect(isPairingUrl('https://127.0.0.1:8796/pair?app_id=x&pairing_token=abc')).toBe(false);
    expect(isPairingUrl('http://127.0.0.1:8796/pair?app_id=x&pairing_token=')).toBe(false);
    expect(isPairingUrl('http://example.com:8796/pair?app_id=x&pairing_token=abc')).toBe(false);
  });
});

describe('capabilities', () => {
  it('detectCapabilities returns a populated report', async () => {
    const report = await detectCapabilities();
    expect(report.extensionVersion).toBeDefined();
    expect(typeof report.privateBrowsingSupported).toBe('boolean');
    expect(typeof report.privateBrowsingGranted).toBe('boolean');
    expect(typeof report.dnrSupported).toBe('boolean');
    expect(typeof report.dnrWithHostAccess).toBe('boolean');
    expect(typeof report.offscreenDocuments).toBe('boolean');
    expect(typeof report.viewportCapture).toBe('boolean');
    expect(Array.isArray(report.unsupportedActions)).toBe(true);
  });

  it('sendCapabilityReport calls sendFn with capabilityReport message', async () => {
    const sent: unknown[] = [];
    await sendCapabilityReport((msg) => sent.push(msg));
    expect(sent.length).toBe(1);
    expect((sent[0] as { requestId: string }).requestId).toBe('capability-report');
    expect((sent[0] as { kind: { case: string } }).kind.case).toBe('capabilityReport');
    expect(
      (sent[0] as { kind: { value: { extensionVersion: string } } }).kind.value.extensionVersion,
    ).toBeDefined();
  });
});
