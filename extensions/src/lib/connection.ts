import { create, fromBinary } from '@bufbuild/protobuf';
import {
  BrowserHelloSchema,
  BrowserWelcomeSchema,
  type CapabilityReport,
  CapabilityReportSchema,
  type ExtensionToHost,
  ExtensionToHostSchema,
  type HostToExtension,
  HostToExtensionSchema,
} from '../gen/lockin/browser/v1/wire_pb';
import { detectPrivateBrowsingCapability } from './private-browsing';

// The install gate treats this as CONNECTED only after BrowserWelcome.
// Until that welcome, the browser is missing.
export type ExtensionLink = 'connected' | 'missing';

export type ExtensionRuntimeMessage =
  | { pairingUrl: string; version: string; userAgent: string }
  | { host: Uint8Array };

let link: ExtensionLink = 'missing';
let pendingHello: ExtensionToHost | null = null;

export function currentLink(): ExtensionLink {
  return link;
}

export function lastHello(): ExtensionToHost | null {
  return pendingHello;
}

export function resetLink(): void {
  link = 'missing';
  pendingHello = null;
}

export function helloFromPairingPage(
  pageUrl: string,
  version: string,
  userAgent = '',
): ExtensionToHost | null {
  const paired = pairingFields(pageUrl);
  link = 'missing';
  if (paired == null) {
    pendingHello = null;
    return null;
  }
  pendingHello = extensionHello({
    appId: paired.appId,
    version,
    userAgent,
    pairingToken: paired.pairingToken,
  });
  return pendingHello;
}

export function receiveHost(message: HostToExtension): ExtensionLink {
  if (message.kind.case === 'welcome') link = 'connected';
  return link;
}

export function hostWelcome(
  deviceId: string,
  heartbeatSeconds: number,
  requestId = 'hello',
): HostToExtension {
  return create(HostToExtensionSchema, {
    requestId,
    kind: {
      case: 'welcome',
      value: create(BrowserWelcomeSchema, { deviceId, heartbeatSeconds }),
    },
  });
}

export function applyExtensionMessage(message: ExtensionRuntimeMessage): ExtensionLink {
  if ('pairingUrl' in message) {
    helloFromPairingPage(message.pairingUrl, message.version, message.userAgent);
    return link;
  }
  try {
    return receiveHost(fromBinary(HostToExtensionSchema, message.host));
  } catch {
    resetLink();
    return link;
  }
}

function extensionHello(input: {
  appId: string;
  version: string;
  userAgent: string;
  pairingToken: Uint8Array;
}): ExtensionToHost {
  return create(ExtensionToHostSchema, {
    requestId: 'hello',
    kind: {
      case: 'hello',
      value: create(BrowserHelloSchema, {
        appId: input.appId,
        extensionVersion: input.version,
        userAgent: input.userAgent,
        pairingToken: input.pairingToken,
      }),
    },
  });
}

export function browserAppId(userAgent: string): string {
  if (isAndroidFirefox(userAgent)) return 'org.mozilla.fenix';
  if (/LibreWolf/i.test(userAgent)) return 'librewolf';
  if (/Floorp/i.test(userAgent)) return 'floorp';
  if (/Waterfox/i.test(userAgent)) return 'waterfox';
  if (/Zen/i.test(userAgent)) return 'zen';
  if (/Firefox/i.test(userAgent)) return 'firefox';
  if (/Vivaldi/i.test(userAgent)) return 'vivaldi-stable';
  if (/Edg\//i.test(userAgent)) return 'microsoft-edge';
  if (/OPR\/|Opera/i.test(userAgent)) return 'opera';
  if (/Brave/i.test(userAgent)) return 'brave-browser';
  if (/Chromium/i.test(userAgent)) return 'chromium';
  return 'google-chrome';
}

export function isAndroidFirefox(userAgent: string): boolean {
  return /Android/i.test(userAgent) && /Firefox/i.test(userAgent);
}

export type StartupTransport = { kind: 'native' } | { kind: 'socket'; url: string };

export function startupTransport(userAgent: string, pairedSocket = ''): StartupTransport {
  if (pairedSocket) return { kind: 'socket', url: pairedSocket };
  if (isAndroidFirefox(userAgent)) return { kind: 'socket', url: 'ws://127.0.0.1:8796/ext' };
  return { kind: 'native' };
}

export function desktopHello(version: string, userAgent: string): ExtensionToHost {
  return extensionHello({
    appId: browserAppId(userAgent),
    version,
    userAgent,
    pairingToken: new Uint8Array(),
  });
}

export const LOOPBACK_SOCKET = /^ws:\/\/(127\.0\.0\.1|localhost):8796\/ext$/;

export function isLoopbackSocket(socket: string): boolean {
  return LOOPBACK_SOCKET.test(socket);
}

export function loopbackSocket(pageUrl: string): string | null {
  if (!isPairingUrl(pageUrl)) return null;
  let url: URL;
  try {
    url = new URL(pageUrl);
  } catch {
    return null;
  }
  const socket = url.searchParams.get('socket')?.trim() ?? '';
  return LOOPBACK_SOCKET.test(socket) ? socket : null;
}

export function isPairingUrl(pageUrl: string): boolean {
  let url: URL;
  try {
    url = new URL(pageUrl);
  } catch {
    return false;
  }
  const appId = url.searchParams.get('app_id')?.trim() ?? '';
  const token = url.searchParams.get('pairing_token') ?? '';
  return (
    url.protocol === 'http:' &&
    (url.hostname === '127.0.0.1' || url.hostname === 'localhost') &&
    url.port === '8796' &&
    url.pathname === '/pair' &&
    appId.length > 0 &&
    token.length > 0
  );
}

function pairingFields(pageUrl: string): { appId: string; pairingToken: Uint8Array } | null {
  if (!isPairingUrl(pageUrl)) return null;
  let url: URL;
  try {
    url = new URL(pageUrl);
  } catch {
    return null;
  }
  const appId = url.searchParams.get('app_id')?.trim() ?? '';
  const token = url.searchParams.get('pairing_token') ?? '';
  if (appId.length === 0 || token.length === 0) return null;
  return { appId, pairingToken: new TextEncoder().encode(token) };
}

export function helloFromStoredPairing(
  appId: string,
  pairingToken: string,
  version: string,
  userAgent = '',
): ExtensionToHost | null {
  if (!appId.trim() || !pairingToken) return null;
  pendingHello = extensionHello({
    appId: appId.trim(),
    version,
    userAgent,
    pairingToken: new TextEncoder().encode(pairingToken),
  });
  return pendingHello;
}

export async function detectCapabilities(): Promise<CapabilityReport> {
  const manifest = browser.runtime.getManifest();
  const { supported, granted } = await detectPrivateBrowsingCapability();
  return create(CapabilityReportSchema, {
    extensionVersion: manifest.version,
    privateBrowsingSupported: supported,
    privateBrowsingGranted: granted,
    dnrSupported: true,
    dnrWithHostAccess: typeof browser.declarativeNetRequest?.updateDynamicRules === 'function',
    offscreenDocuments: typeof browser.offscreen?.createDocument === 'function',
    unsupportedActions: [],
    viewportCapture: typeof browser.tabs?.captureVisibleTab === 'function',
    nightCover: true,
  });
}

export async function sendCapabilityReport(sendFn: (msg: ExtensionToHost) => void): Promise<void> {
  const report = await detectCapabilities();
  sendFn(
    create(ExtensionToHostSchema, {
      requestId: 'capability-report',
      kind: { case: 'capabilityReport', value: report },
    }),
  );
}
