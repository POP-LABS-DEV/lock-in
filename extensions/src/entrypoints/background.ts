import { create, fromJson, type JsonValue, toJson } from '@bufbuild/protobuf';
import {
  ExtensionToHostSchema,
  type HostToExtension,
  type PageAction,
  PageActionSchema,
  type PolicyPush,
  PolicyPushSchema,
  type ServiceHostGroup,
  type WebAppPack,
  WebAppPackSchema,
} from '../gen/lockin/browser/v1/wire_pb';
import type { Flow } from '../gen/lockin/policy/v1/flow_pb';
import type { Verdict } from '../gen/lockin/policy/v1/verdict_pb';
import {
  applyExtensionMessage,
  browserAppId,
  desktopHello,
  helloFromStoredPairing,
  isAndroidFirefox,
  isLoopbackSocket,
  isPairingUrl,
  lastHello,
  loopbackSocket,
  receiveHost,
  resetLink,
  sendCapabilityReport,
  startupTransport,
} from '../lib/connection';
import { policyDnrRules } from '../lib/dnr';
import { isFailClosedView, resolvePage } from '../lib/enforce';
import { KeywordChecks, keywordPolicy, refreshKeywordTab } from '../lib/keyword-background';
import { browserKeywordRules, decideKeyword, keywordHaystack } from '../lib/keywords';
import { NavigationChecks } from '../lib/navigation';
import { networkControlMessage } from '../lib/network-control';
import {
  createActionStatusReport,
  filterActionsForOrigin,
  validatePageAction,
} from '../lib/page-actions';
import { decidePage } from '../lib/policy';
import { onPrivateBrowsingPermissionChange } from '../lib/private-browsing';
import { proxyReportMessage } from '../lib/proxy-guard';
import { captureViewport } from '../lib/viewport';
import type { PackSelectorHit } from '../lib/web-packs';
import {
  actionStatusReportMessage,
  appSignalReportMessage,
  blockedPageUrl,
  decodeNative,
  decodeSocket,
  encodeNative,
  encodeSocket,
  frontendDetectedMessage,
  HEARTBEAT_FALLBACK_SECONDS,
  heartbeatMessage,
  NATIVE_HOST,
  PAGE_CHECK_ATTEMPTS,
  PAGE_CHECK_TIMEOUT_MS,
  type PageView,
  pageBlockResultMessage,
  pageCheckMessage,
  policyPullMessage,
  reconnectDelayMs,
  ScreenBlockResultSchema,
  screenBlockResultMessage,
  usageMessage,
  viewFromVerdict,
  viewportCaptureResultMessage,
} from '../lib/wire';

const POLICY_KEY = 'policyPush';
const SOCKET_KEY = 'loopbackSocket';
const PAIRING_TOKEN_KEY = 'pairingToken';
const PAIRING_APP_ID_KEY = 'pairingAppId';
const CONNECTION_WAIT_TIMEOUT_MS = 4000;

type Outbound = { native: JsonValue } | { socket: Uint8Array };

let flows: Flow[] = [];
let serviceHosts: ServiceHostGroup[] = [];
let webAppPacks: WebAppPack[] = [];
let revision = 0n;
let forceSafeSearch = false;
let youtubeRestrictedMode = false;
let lastPolicyJson = '';
let policyReady: Promise<void> = Promise.resolve();
let keywordEpoch = crypto.randomUUID();
const pageActions = new Map<string, PageAction>(); // keyed by action ID
let nonce = 0n;
const networkWaiters: Array<
  (result: {
    ok: boolean;
    reason: string;
    running: boolean;
    activeUpstreamId: string;
    servers: Array<{ id: string; name: string }>;
  }) => void
> = [];
let socketUrl = '';
let storedPairingToken = '';
let storedPairingAppId = '';
let nativePort: Browser.runtime.Port | null = null;
let socket: WebSocket | null = null;
let hostWelcomed = false;
const connectionWaiters: Array<(ready: boolean) => void> = [];
let heartbeatTimer: ReturnType<typeof setInterval> | null = null;
let reconnectTimer: ReturnType<typeof setTimeout> | null = null;
let reconnectAttempt = 0;
let requestSerial = 0;
const pending = new Map<string, (verdict: Verdict | null) => void>();
const viewportTargets = new Map<string, { tabId: number; url: string }>();
const lastUrlByTab = new Map<number, string>();
const navigationChecks = new NavigationChecks();
const keywordChecks = new KeywordChecks();
const nightCoveredTabs = new Set<number>();
let privateBrowsingCleanup: (() => void) | null = null;

export default defineBackground(() => {
  browser.runtime.onInstalled.addListener(() => {
    void wake();
  });
  browser.runtime.onStartup.addListener(() => {
    void wake();
  });
  browser.alarms.onAlarm.addListener((alarm) => {
    if (alarm.name === 'lockin.heartbeat') send(heartbeatMessage(nonce));
    if (alarm.name === 'lockin.reconnect') connect();
    if (alarm.name === 'lockin.policy') send(policyPullMessage(revision));
  });
  browser.webNavigation.onBeforeNavigate.addListener((details) => {
    if (details.frameId !== 0) {
      if (/^https?:\/\//i.test(details.url)) {
        void enforceSubframe(details.tabId, details.frameId, details.url);
      }
      return;
    }
    keywordChecks.invalidate(details.tabId);
    if (!/^https?:\/\//i.test(details.url)) {
      navigationChecks.invalidate(details.tabId);
      return;
    }
    lastUrlByTab.set(details.tabId, details.url);
    void enforceTab(details.tabId, details.url);
  });
  browser.webNavigation.onCommitted.addListener((details) => {
    if (details.frameId !== 0 && /^https?:\/\//i.test(details.url)) {
      void enforceSubframe(details.tabId, details.frameId, details.url);
    }
  });
  browser.webNavigation.onHistoryStateUpdated.addListener((details) => {
    if (details.frameId !== 0 || !/^https?:\/\//i.test(details.url)) return;
    keywordChecks.invalidate(details.tabId);
    lastUrlByTab.set(details.tabId, details.url);
    void refreshKeywordTab(details.tabId);
    void enforceTab(details.tabId, details.url);
  });
  browser.tabs.onActivated.addListener((activeInfo) => {
    void enforceTabById(activeInfo.tabId);
  });
  browser.tabs.onRemoved.addListener((tabId) => {
    lastUrlByTab.delete(tabId);
    keywordChecks.invalidate(tabId);
    navigationChecks.invalidate(tabId);
    nightCoveredTabs.delete(tabId);
  });
  browser.tabs.onUpdated.addListener((tabId, changeInfo, tab) => {
    const url = changeInfo.url ?? tab.url;
    if (tab.active && url?.startsWith(browser.runtime.getURL('/blocked.html'))) {
      const flowId = new URL(url).searchParams.get('flow');
      if (flowId) reportPageBlock(flowId, true, 'blocked_page_loaded');
      return;
    }
    if (changeInfo.url && /^https?:\/\//i.test(changeInfo.url)) {
      lastUrlByTab.set(tabId, changeInfo.url);
      void enforceTab(tabId, changeInfo.url);
    }
  });
  browser.runtime.onMessage.addListener((message, sender, sendResponse) => {
    void onRuntimeMessage(message, sender).then(sendResponse);
    return true;
  });
  void wake();
});

async function wake(): Promise<void> {
  hostWelcomed = false;
  resetLink();
  policyReady = restore();
  await policyReady;
  await syncRules();
  browser.alarms.create('lockin.heartbeat', { periodInMinutes: 0.5 });
  browser.alarms.create('lockin.policy', { periodInMinutes: 1 });
  connect();
  setupPrivateBrowsingListener();
}

async function restore(): Promise<void> {
  const stored = await browser.storage.local.get([
    POLICY_KEY,
    SOCKET_KEY,
    PAIRING_TOKEN_KEY,
    PAIRING_APP_ID_KEY,
  ]);
  const saved = stored[SOCKET_KEY];
  socketUrl = typeof saved === 'string' && isLoopbackSocket(saved) ? saved : '';
  storedPairingToken =
    typeof stored[PAIRING_TOKEN_KEY] === 'string' ? stored[PAIRING_TOKEN_KEY] : '';
  storedPairingAppId =
    typeof stored[PAIRING_APP_ID_KEY] === 'string' ? stored[PAIRING_APP_ID_KEY] : '';
  const userAgent = typeof navigator === 'undefined' ? '' : navigator.userAgent;
  if (isAndroidFirefox(userAgent) && storedPairingAppId && storedPairingToken) {
    helloFromStoredPairing(
      storedPairingAppId,
      storedPairingToken,
      browser.runtime.getManifest().version,
      userAgent,
    );
  }
  const policy = policyFromJson(stored[POLICY_KEY]);
  if (!policy) return;
  flows = policy.flows;
  serviceHosts = policy.serviceHosts;
  webAppPacks = policy.webAppPacks;
  revision = policy.revision;
  forceSafeSearch = policy.forceSafeSearch;
  youtubeRestrictedMode = policy.youtubeRestrictedMode;
  pageActions.clear();
  for (const action of policy.pageActions) {
    pageActions.set(action.id, action);
  }
}

function connect(): void {
  if (reconnectTimer) {
    clearTimeout(reconnectTimer);
    reconnectTimer = null;
  }
  const transport = startupTransport(navigator.userAgent, socketUrl);
  if (transport.kind === 'socket') connectSocket(transport.url);
  else connectNative();
}

function connectNative(): void {
  hostWelcomed = false;
  closeSocket();
  try {
    nativePort = browser.runtime.connectNative(NATIVE_HOST);
  } catch {
    nativePort = null;
    scheduleReconnect();
    return;
  }
  nativePort.onMessage.addListener((message) => {
    const decoded = decodeNative(message);
    if (decoded) void onHost(decoded);
  });
  nativePort.onDisconnect.addListener(() => {
    nativePort = null;
    hostWelcomed = false;
    stopHeartbeat();
    failPending();
    void enforceActiveTabs(true);
    scheduleReconnect();
  });
  sendHello();
}

function connectSocket(url: string): void {
  hostWelcomed = false;
  disconnectNative();
  closeSocket();
  logExtension('socket_connecting', { attempt: reconnectAttempt });
  let opened: WebSocket;
  try {
    opened = new WebSocket(url);
  } catch (error) {
    logExtension('socket_create_failed', { error: errorName(error) });
    scheduleReconnect();
    return;
  }
  opened.binaryType = 'arraybuffer';
  socket = opened;
  opened.onopen = () => {
    reconnectAttempt = 0;
    logExtension('socket_open');
    sendHello();
  };
  opened.onmessage = (event) => {
    const bytes = event.data instanceof ArrayBuffer ? new Uint8Array(event.data) : null;
    if (!bytes) {
      logExtension('socket_message_ignored', { data_type: typeof event.data });
      return;
    }
    const decoded = decodeSocket(bytes);
    if (!decoded) {
      logExtension('socket_decode_failed', { bytes: bytes.byteLength });
      return;
    }
    void onHost(decoded).catch((error: unknown) => {
      logExtension('host_message_failed', { error: errorName(error) });
    });
  };
  opened.onerror = () => {
    logExtension('socket_error', { ready_state: opened.readyState });
  };
  opened.onclose = (event) => {
    if (socket !== opened) return;
    socket = null;
    hostWelcomed = false;
    logExtension('socket_closed', {
      code: event.code,
      reason: safeDiagnostic(event.reason),
      was_clean: event.wasClean,
    });
    stopHeartbeat();
    failPending();
    void enforceActiveTabs(true);
    scheduleReconnect();
  };
}

function scheduleReconnect(): void {
  if (nativePort || socket || reconnectTimer) return;
  const delayMs = reconnectDelayMs(reconnectAttempt);
  reconnectAttempt += 1;
  logExtension('reconnect_scheduled', { delay_ms: delayMs, attempt: reconnectAttempt });
  reconnectTimer = setTimeout(() => {
    reconnectTimer = null;
    connect();
  }, delayMs);
  browser.alarms.create('lockin.reconnect', { delayInMinutes: Math.max(delayMs / 60_000, 0.05) });
}

function sendHello(): void {
  const version = browser.runtime.getManifest().version;
  const userAgent = typeof navigator === 'undefined' ? '' : navigator.userAgent;
  const hello =
    lastHello() ??
    (isAndroidFirefox(userAgent) && storedPairingAppId && storedPairingToken
      ? helloFromStoredPairing(storedPairingAppId, storedPairingToken, version, userAgent)
      : null) ??
    desktopHello(version, userAgent);
  send(hello);
  send(policyPullMessage(revision));
  // Send initial capability report after hello
  void sendCapabilityReport(send);
  void sendProxyReport();
}

async function sendProxyReport(): Promise<void> {
  send(await proxyReportMessage());
}

function setupPrivateBrowsingListener(): void {
  if (privateBrowsingCleanup) {
    privateBrowsingCleanup();
  }
  privateBrowsingCleanup = onPrivateBrowsingPermissionChange(async (_granted) => {
    // Re-report capabilities when private browsing permission changes
    await sendCapabilityReport(send);
    // If requirePrivateBrowsing is true and permission was revoked, browser becomes unprotected
    // Host will handle unregistering the browser based on capability report
  });
}

function send(message: Parameters<typeof encodeNative>[0]): void {
  const outbound = nativePort
    ? { native: encodeNative(message) }
    : socket?.readyState === WebSocket.OPEN
      ? { socket: encodeSocket(message) }
      : null;
  post(outbound);
}

function post(outbound: Outbound | null): void {
  if (!outbound) {
    scheduleReconnect();
    return;
  }
  if ('native' in outbound && nativePort) {
    try {
      nativePort.postMessage(outbound.native);
    } catch {
      nativePort = null;
      scheduleReconnect();
    }
    return;
  }
  if ('socket' in outbound && socket?.readyState === WebSocket.OPEN) {
    const copy = new ArrayBuffer(outbound.socket.byteLength);
    new Uint8Array(copy).set(outbound.socket);
    socket.send(copy);
  }
}

async function onHost(message: HostToExtension): Promise<void> {
  receiveHost(message);
  if (message.kind.case === 'welcome') {
    hostWelcomed = true;
    resolveConnectionWaiters(true);
    reconnectAttempt = 0;
    const seconds = message.kind.value.heartbeatSeconds || HEARTBEAT_FALLBACK_SECONDS;
    stopHeartbeat();
    heartbeatTimer = setInterval(async () => {
      nonce += 1n;
      send(heartbeatMessage(nonce));
      // Periodic capability re-report to catch Firefox private browsing permission changes
      // (Firefox doesn't fire events when "Run in private windows" is toggled)
      await sendCapabilityReport(send);
      await sendProxyReport();
    }, seconds * 1000);
    await sendCapabilityReport(send);
    await sendProxyReport();
    void enforceActiveTabs();
    return;
  }
  if (message.kind.case === 'networkControlResult') {
    const pending = networkWaiters.shift();
    pending?.(message.kind.value);
    return;
  }
  if (message.kind.case === 'policyPush') {
    const push = message.kind.value;
    const nextJson = JSON.stringify(toJson(PolicyPushSchema, push));
    const policyChanged = nextJson !== lastPolicyJson;
    flows = push.flows;
    serviceHosts = push.serviceHosts;
    webAppPacks = push.webAppPacks;
    revision = push.revision;
    forceSafeSearch = push.forceSafeSearch;
    youtubeRestrictedMode = push.youtubeRestrictedMode;

    const now = Date.now();
    const newActionIds = new Set<string>();

    // Validate and store new actions
    for (const action of push.pageActions) {
      newActionIds.add(action.id);
      const validation = validatePageAction(action, now);
      if (validation.valid) {
        pageActions.set(action.id, action);
        send(actionStatusReportMessage(createActionStatusReport(action.id, true)));
      } else {
        send(
          actionStatusReportMessage(createActionStatusReport(action.id, false, validation.error)),
        );
      }
    }

    // Stale detection: remove actions not in new policy
    for (const [id, _action] of pageActions) {
      if (!newActionIds.has(id)) {
        pageActions.delete(id);
        send(actionStatusReportMessage(createActionStatusReport(id, false, 'stale')));
      }
    }

    if (policyChanged) {
      lastPolicyJson = nextJson;
      keywordEpoch = crypto.randomUUID();
      void browser.tabs
        .query({})
        .then((tabs) => {
          for (const tab of tabs)
            if (tab.id !== undefined && tab.url && /^https?:\/\//i.test(tab.url))
              void refreshKeywordTab(tab.id);
        })
        .catch(() => undefined);
      await browser.storage.local.set({ [POLICY_KEY]: toJson(PolicyPushSchema, push) });
      await syncRules();
    }
    await sendCapabilityReport(send);
    void enforceActiveTabs();
    return;
  }
  if (message.kind.case === 'pageCheckResult') {
    pending.get(message.requestId)?.(message.kind.value.verdict ?? null);
    pending.delete(message.requestId);
    return;
  }
  if (message.kind.case === 'nightRecheck') {
    void enforceActiveTabs(true);
    return;
  }
  if (message.kind.case === 'viewportCapture') {
    const started = Date.now();
    logExtension('viewport_request_received', { request_id: message.requestId });
    const result = await captureViewport(message.kind.value, (target) => {
      viewportTargets.set(message.requestId, target);
      while (viewportTargets.size > 8) {
        const oldest = viewportTargets.keys().next().value;
        if (oldest) viewportTargets.delete(oldest);
      }
    });
    logExtension('viewport_capture_result', {
      request_id: message.requestId,
      ok: result.ok,
      width: result.width,
      height: result.height,
      jpeg_bytes: result.jpegBytes.byteLength,
      elapsed_ms: Date.now() - started,
      error: safeDiagnostic(result.error),
    });
    const transport = nativePort
      ? 'native'
      : socket?.readyState === WebSocket.OPEN
        ? 'socket'
        : 'unavailable';
    send(viewportCaptureResultMessage(message.requestId, result));
    logExtension('viewport_response_queued', {
      request_id: message.requestId,
      transport,
    });
    return;
  }
  if (message.kind.case === 'screenBlock') {
    const target = viewportTargets.get(message.kind.value.viewportRequestId);
    viewportTargets.delete(message.kind.value.viewportRequestId);
    let redirected = false;
    let reason = 'capture_target_missing';
    if (target) {
      try {
        const tab = await browser.tabs.get(target.tabId);
        const active = await browser.tabs.query({ active: true, currentWindow: true });
        if (tab.url !== target.url || active[0]?.id !== target.tabId) {
          reason = 'capture_target_changed';
        } else {
          const view = {
            shouldBlock: true,
            flowId: message.kind.value.flowId,
            headline: message.kind.value.headline,
            detail: message.kind.value.detail,
            cause: 'screen' as const,
          };
          const result = await redirectToBlockedPage(target.tabId, view, target.url);
          redirected = result.redirected;
          reason = result.reason;
        }
      } catch (error) {
        reason = errorName(error);
      }
    }
    logExtension('screen_block_redirect', { request_id: message.requestId, redirected, reason });
    send(
      screenBlockResultMessage(
        message.requestId,
        create(ScreenBlockResultSchema, { redirected, reason }),
      ),
    );
  }
}

let syncRulesQueue: Promise<void> = Promise.resolve();

function syncRules(): Promise<void> {
  syncRulesQueue = syncRulesQueue
    .catch(() => {})
    .then(async () => {
      if (!browser.declarativeNetRequest?.updateDynamicRules) return;
      const existing = await browser.declarativeNetRequest.getDynamicRules();
      const rules = policyDnrRules(flows, { forceSafeSearch, youtubeRestrictedMode }, serviceHosts);
      const removeIds = Array.from(
        new Set([...existing.map((rule) => rule.id), ...rules.map((rule) => rule.id)]),
      );
      await browser.declarativeNetRequest.updateDynamicRules({
        removeRuleIds: removeIds,
        addRules: rules,
      });
    });
  return syncRulesQueue;
}

async function enforceTab(tabId: number, url: string, force = false): Promise<void> {
  await policyReady;
  const attempt = navigationChecks.begin(tabId, url, force);
  if (attempt === null) return;
  let blockedView: PageView | null = null;
  try {
    const view = await resolvePageOrKeyword(url, tabId);
    blockedView = view.shouldBlock ? view : null;
    if (!navigationChecks.isCurrent(tabId, attempt)) {
      if (blockedView) reportPageBlock(blockedView.flowId, false, 'navigation_superseded');
      return;
    }
    if (view.cause === 'night' || !view.shouldBlock) {
      noteNightCoverage(tabId, view);
      await browser.tabs
        .sendMessage(
          tabId,
          { type: 'night.cover', headline: view.cause === 'night' ? view.headline : null },
          { frameId: 0 },
        )
        .catch(() => undefined);
      return;
    }
    nightCoveredTabs.delete(tabId);
    const result = await redirectToBlockedPage(tabId, view, url);
    reportPageBlock(view.flowId, result.redirected, result.reason);
  } catch (error) {
    if (blockedView) reportPageBlock(blockedView.flowId, false, errorName(error));
  } finally {
    navigationChecks.finish(tabId, attempt);
  }
}

function reportPageBlock(flowId: string, redirected: boolean, reason: string): void {
  logExtension('page_block_redirect', { flow_id: flowId, redirected, reason });
  send(pageBlockResultMessage(flowId, redirected, reason));
}

function noteNightCoverage(tabId: number, view: PageView): void {
  if (view.cause === 'night') nightCoveredTabs.add(tabId);
  else nightCoveredTabs.delete(tabId);
}

async function enforceTabById(tabId: number, force = false): Promise<void> {
  try {
    const tab = await browser.tabs.get(tabId);
    if (!tab.url || !/^https?:\/\//i.test(tab.url)) {
      nightCoveredTabs.delete(tabId);
      return;
    }
    lastUrlByTab.set(tabId, tab.url);
    await enforceTab(tabId, tab.url, force);
  } catch {
    /* tab closed before check */
  }
}

async function enforceActiveTabs(nightRecheck = false): Promise<void> {
  try {
    const activeTabs = await browser.tabs.query({ active: true });
    const remaining = nightRecheck ? new Set(nightCoveredTabs) : new Set<number>();
    for (const tab of activeTabs) {
      if (tab.id === undefined || !tab.url || !/^https?:\/\//i.test(tab.url)) continue;
      remaining.delete(tab.id);
      lastUrlByTab.set(tab.id, tab.url);
      void enforceTab(tab.id, tab.url, nightRecheck);
    }
    for (const tabId of remaining) void enforceTabById(tabId, true);
  } catch {
    /* browser unavailable */
  }
}

function enrichPageView(view: PageView): PageView {
  if (!view.shouldBlock || view.ruleTitle || !view.flowId) return view;
  const title = flows.find((flow) => flow.id === view.flowId)?.title?.trim();
  return title ? { ...view, ruleTitle: title } : view;
}

async function redirectToBlockedPage(
  tabId: number,
  view: PageView,
  sourceUrl: string,
): Promise<{ redirected: boolean; reason: string }> {
  keywordChecks.invalidate(tabId);
  const enriched = enrichPageView(view);
  try {
    await browser.tabs.update(tabId, {
      url:
        enriched.redirectUrl ??
        blockedPageUrl(browser.runtime.getURL('/blocked.html'), enriched, sourceUrl),
    });
    return { redirected: true, reason: 'redirected' };
  } catch (error) {
    return { redirected: false, reason: errorName(error) };
  }
}

async function resolvePageOrKeyword(
  url: string,
  tabId: number,
  pageSelectors: PackSelectorHit[] = [],
): Promise<PageView> {
  const view = await resolvePage(
    flows,
    url,
    transportReady(),
    (target) => ask(target, tabId, pageSelectors),
    serviceHosts,
    webAppPacks,
    pageSelectors,
    () => waitForConnection(),
  );
  if (view.shouldBlock) return enrichPageView(view);
  const kw = keywordView(keywordHaystack(url));
  return kw ? enrichPageView(kw) : view;
}

async function enforceSubframe(tabId: number, frameId: number, url: string): Promise<void> {
  await policyReady;
  try {
    const view = await resolvePage(
      flows,
      url,
      transportReady(),
      (target) => ask(target, tabId),
      serviceHosts,
      webAppPacks,
      [],
      () => waitForConnection(),
    );
    if (!view.shouldBlock || view.cause === 'night') return;
    await browser.tabs
      .sendMessage(tabId, { type: 'frame.block' }, { frameId })
      .catch(() => undefined);
  } catch {
    /* subframe closed */
  }
}

function sendFrontendDetected(
  url: string,
  host: string,
  serviceId: string,
  frontend: string,
  tabId: number,
): Promise<Verdict | null> {
  requestSerial += 1;
  const requestId = `fd-${tabId}-${requestSerial}`;
  return new Promise((resolve) => {
    const timer = setTimeout(() => {
      pending.delete(requestId);
      resolve(null);
    }, PAGE_CHECK_TIMEOUT_MS);
    pending.set(requestId, (verdict) => {
      clearTimeout(timer);
      pending.delete(requestId);
      resolve(verdict);
    });
    send(frontendDetectedMessage(url, host, serviceId, frontend, tabId, requestId));
  });
}

function keywordView(haystack: string): PageView | null {
  const decision = decideKeyword(flows, haystack, helloAppId());
  if (decision.kind !== 'block') return null;
  return {
    shouldBlock: true,
    flowId: decision.flowId,
    headline: decision.headline,
    detail: decision.detail,
    cause: 'keyword',
  };
}

function keywordRevision() {
  return `${revision}:${keywordEpoch}`;
}

async function keywordRedirect(
  tabId: number,
  url: string,
  flowId: string,
  policy: unknown,
  check: string,
) {
  const stale = { stale: true };
  if (
    policy !== keywordRevision() ||
    !browserKeywordRules(flows, helloAppId()).some((rule) => rule.flowId === flowId)
  )
    return stale;
  const flow = flows.find((flow) => flow.id === flowId);
  if (!flow) return stale;
  const page = await keywordChecks.confirm(tabId, url, check, flow, resolvePageOrKeyword);
  if (!page || policy !== keywordRevision()) return stale;
  if (page.cause === 'night') {
    noteNightCoverage(tabId, page);
    return page;
  }
  const view = enrichPageView(page);
  const result = await redirectToBlockedPage(tabId, view, url);
  reportPageBlock(view.flowId, result.redirected, result.reason);
  return {
    ...view,
    redirectUrl: result.redirected
      ? ''
      : (view.redirectUrl ?? blockedPageUrl(browser.runtime.getURL('/blocked.html'), view, url)),
  };
}

function helloAppId(): string {
  const hello = lastHello();
  if (hello?.kind.case === 'hello' && hello.kind.value.appId) {
    return hello.kind.value.appId;
  }
  return browserAppId(typeof navigator === 'undefined' ? '' : navigator.userAgent);
}

function ask(
  url: string,
  tabId: number,
  pageSelectors: PackSelectorHit[] = [],
): Promise<Verdict | null> {
  requestSerial += 1;
  const requestId = `page-${tabId}-${requestSerial}`;
  return new Promise((resolve) => {
    let attempt = 0;
    const once = () => {
      attempt += 1;
      const timer = setTimeout(() => {
        if (attempt < PAGE_CHECK_ATTEMPTS && transportUp()) {
          once();
          return;
        }
        pending.delete(requestId);
        resolve(null);
      }, PAGE_CHECK_TIMEOUT_MS);
      pending.set(requestId, (verdict) => {
        clearTimeout(timer);
        pending.delete(requestId);
        resolve(verdict);
      });
      send(pageCheckMessage(url, tabId, requestId, pageSelectors));
    };
    once();
  });
}

function transportUp(): boolean {
  return nativePort !== null || socket?.readyState === WebSocket.OPEN;
}

function transportReady(): boolean {
  return transportUp() && hostWelcomed;
}

function resolveConnectionWaiters(ready: boolean): void {
  if (connectionWaiters.length === 0) return;
  const waiters = connectionWaiters.splice(0, connectionWaiters.length);
  for (const waiter of waiters) waiter(ready);
}

function waitForConnection(timeoutMs = CONNECTION_WAIT_TIMEOUT_MS): Promise<boolean> {
  if (transportReady()) return Promise.resolve(true);
  if (!nativePort && !socket && !reconnectTimer) connect();
  return new Promise((resolve) => {
    let settled = false;
    const finish = (ready: boolean) => {
      if (settled) return;
      settled = true;
      clearTimeout(timer);
      const index = connectionWaiters.indexOf(finish);
      if (index >= 0) connectionWaiters.splice(index, 1);
      resolve(ready);
    };
    const timer = setTimeout(() => finish(transportReady()), timeoutMs);
    connectionWaiters.push(finish);
  });
}

function senderPageUrl(sender: Browser.runtime.MessageSender): string {
  return sender.url ?? sender.tab?.url ?? '';
}

function isExtensionPage(
  sender: Browser.runtime.MessageSender,
  path: '/blocked.html' | '/popup.html',
): boolean {
  const expected = browser.runtime.getURL(path);
  const url = sender.url ?? '';
  return url === expected || url.startsWith(`${expected}?`) || url.startsWith(`${expected}#`);
}

function originFromSender(sender: Browser.runtime.MessageSender): string {
  try {
    const origin = new URL(senderPageUrl(sender)).origin;
    return origin === 'null' ? '' : origin;
  } catch {
    return '';
  }
}

async function onRuntimeMessage(
  message: unknown,
  sender: Browser.runtime.MessageSender,
): Promise<unknown> {
  if (sender.id !== browser.runtime.id) return undefined;
  if (typeof message !== 'object' || message === null) return undefined;
  const record = message as {
    pairingUrl?: unknown;
    host?: unknown;
    type?: unknown;
    url?: unknown;
    title?: unknown;
    text?: unknown;
    hostName?: unknown;
    path?: unknown;
    foregroundMs?: unknown;
    origin?: unknown;
    actionId?: unknown;
    action?: unknown;
    upstreamId?: unknown;
    route?: unknown;
    supported?: unknown;
    error?: unknown;
    cause?: unknown;
    flowId?: unknown;
    revision?: unknown;
    check?: unknown;
    serviceId?: unknown;
    frontend?: unknown;
    pageSelectors?: unknown;
    extensionId?: unknown;
    signalPrefix?: unknown;
    active?: unknown;
    target?: unknown;
    elapsedMs?: unknown;
  };
  if (typeof record.pairingUrl === 'string') {
    const userAgent = typeof navigator === 'undefined' ? '' : navigator.userAgent;
    if (!isAndroidFirefox(userAgent)) return undefined;
    const pageUrl = sender.url ?? '';
    if (!isPairingUrl(pageUrl)) return undefined;
    const version = browser.runtime.getManifest().version;
    applyExtensionMessage({ pairingUrl: pageUrl, version, userAgent });
    const hello = lastHello();
    if (hello?.kind.case === 'hello' && hello.kind.value.pairingToken.byteLength > 0) {
      storedPairingAppId = hello.kind.value.appId;
      storedPairingToken = new TextDecoder().decode(hello.kind.value.pairingToken);
      await browser.storage.local.set({
        [PAIRING_APP_ID_KEY]: storedPairingAppId,
        [PAIRING_TOKEN_KEY]: storedPairingToken,
      });
    }
    const socketFromPage = loopbackSocket(pageUrl);
    if (socketFromPage) {
      socketUrl = socketFromPage;
      await browser.storage.local.set({ [SOCKET_KEY]: socketFromPage });
      connectSocket(socketFromPage);
      return { ok: true };
    }
    sendHello();
    return { ok: true };
  }
  if (record.type === 'night.open' && sender.tab?.id !== undefined && nativePort) {
    send(create(ExtensionToHostSchema, { kind: { case: 'nightRouteRequest', value: {} } }));
    return { ok: true };
  }
  if (record.type === 'night.goBack' && sender.tab?.id !== undefined) {
    const [other] = (await browser.tabs.query({ windowId: sender.tab.windowId })).filter(
      (tab) => tab.id !== undefined && tab.id !== sender.tab?.id,
    );
    if (other?.id !== undefined) {
      await browser.tabs.update(other.id, { active: true });
    } else {
      await browser.tabs.create({ windowId: sender.tab.windowId });
    }
    return { ok: true };
  }
  if (record.type === 'content.evaluateUrl' && typeof record.url === 'string') {
    await policyReady;
    const tabId = sender.tab?.id;
    const pageSelectors = Array.isArray(record.pageSelectors)
      ? (record.pageSelectors as PackSelectorHit[]).filter(
          (s) =>
            s &&
            typeof s.extensionId === 'string' &&
            typeof s.kind === 'string' &&
            typeof s.key === 'string',
        )
      : [];
    const view = await resolvePageOrKeyword(record.url, tabId ?? 0, pageSelectors);
    if (tabId !== undefined && sender.frameId === 0) noteNightCoverage(tabId, view);
    if (!view.shouldBlock || view.cause === 'night') return view;
    const fallbackUrl =
      view.redirectUrl ?? blockedPageUrl(browser.runtime.getURL('/blocked.html'), view, record.url);
    if (tabId !== undefined) {
      const result = await redirectToBlockedPage(tabId, view, record.url);
      reportPageBlock(view.flowId, result.redirected, result.reason);
      return { ...view, redirectUrl: result.redirected ? '' : fallbackUrl };
    }
    return { ...view, redirectUrl: fallbackUrl };
  }
  if (
    record.type === 'content.frontendDetected' &&
    typeof record.url === 'string' &&
    typeof record.host === 'string' &&
    typeof record.serviceId === 'string' &&
    typeof record.frontend === 'string'
  ) {
    await policyReady;
    const tabId = sender.tab?.id;
    let view: PageView | null = null;
    if (transportUp()) {
      const verdict = await sendFrontendDetected(
        record.url,
        record.host,
        record.serviceId,
        record.frontend,
        tabId ?? 0,
      );
      if (verdict) view = enrichPageView(viewFromVerdict(verdict));
    }
    if (!view) {
      const matched = decidePage(
        flows,
        record.url,
        serviceHosts.map((g) =>
          g.serviceId === record.serviceId
            ? { ...g, aliasHosts: [...g.aliasHosts, record.host as string] }
            : g,
        ),
      );
      if (matched.kind === 'block') {
        view = enrichPageView({
          shouldBlock: true,
          flowId: matched.flowId,
          headline: matched.headline,
          detail: matched.detail,
          ...(matched.redirectUrl ? { redirectUrl: matched.redirectUrl } : {}),
        });
      }
    }
    if (!view?.shouldBlock || view.cause === 'night') return { shouldBlock: false };
    const fallbackUrl =
      view.redirectUrl ?? blockedPageUrl(browser.runtime.getURL('/blocked.html'), view, record.url);
    if (tabId !== undefined) {
      const result = await redirectToBlockedPage(tabId, view, record.url);
      reportPageBlock(view.flowId, result.redirected, result.reason);
      return { ...view, redirectUrl: result.redirected ? '' : fallbackUrl };
    }
    return { ...view, redirectUrl: fallbackUrl };
  }
  if (
    (record.type === 'content.keywordRules' || record.type === 'content.keywordBlock') &&
    typeof record.url === 'string'
  ) {
    if (sender.frameId !== 0 || sender.tab?.id === undefined) return undefined;
    await policyReady;
    if (record.type === 'content.keywordRules')
      return keywordPolicy(
        record.url,
        keywordRevision(),
        flows,
        helloAppId(),
        pageActions.values(),
      );
    if (typeof record.flowId !== 'string' || typeof record.check !== 'string') return undefined;
    return keywordRedirect(sender.tab.id, record.url, record.flowId, record.revision, record.check);
  }
  if (record.type === 'content.keywordSample' && typeof record.url === 'string') {
    const title = typeof record.title === 'string' ? record.title : '';
    const text = typeof record.text === 'string' ? record.text : '';
    const view = keywordView(keywordHaystack(record.url, title, text));
    if (!view) return { shouldBlock: false };
    const fallbackUrl = blockedPageUrl(browser.runtime.getURL('/blocked.html'), view, record.url);
    const tabId = sender.tab?.id;
    if (tabId !== undefined) {
      const result = await redirectToBlockedPage(tabId, view, record.url);
      reportPageBlock(view.flowId, result.redirected, result.reason);
      return { ...view, redirectUrl: result.redirected ? '' : fallbackUrl };
    }
    return { ...view, redirectUrl: fallbackUrl };
  }
  if (record.type === 'usage.report' && typeof record.hostName === 'string') {
    const privateState = sender as Browser.runtime.MessageSender & { incognito?: boolean };
    const isPrivate = privateState.tab?.incognito ?? privateState.incognito ?? false;
    // Private navigation is sent to the host only for live policy evaluation. Never report usage.
    if (isPrivate) return { ok: true };
    send(
      usageMessage(
        record.hostName,
        typeof record.path === 'string' ? record.path : '/',
        Number(record.foregroundMs) || 0,
        Date.now(),
        false,
      ),
    );
    return { ok: true };
  }
  if (typeof record.type === 'string' && record.type.startsWith('blocked.')) {
    if (!isExtensionPage(sender, '/blocked.html')) return undefined;
  }
  if (typeof record.type === 'string' && record.type.startsWith('popup.')) {
    if (!isExtensionPage(sender, '/popup.html')) return undefined;
  }
  if (record.type === 'blocked.recheck') {
    await policyReady;
    // Body keyword blocks must stay put: recheck only has the URL, so it false-allows
    // and location.replace storms Google into anti-bot.
    if (record.cause === 'keyword' || record.cause === 'screen') {
      return { unblocked: false, sticky: true };
    }
    const target = recheckTarget(record.url, sender.tab?.id);
    if (!target) return { unblocked: false };
    const view = await resolvePageOrKeyword(target, sender.tab?.id ?? 0);
    return view.shouldBlock
      ? {
          unblocked: false,
          transient: isFailClosedView(view),
          headline: view.headline,
          detail: view.detail,
          ruleTitle: view.ruleTitle ?? '',
        }
      : { unblocked: true, redirectUrl: target };
  }
  if (record.type === 'blocked.closeTab') {
    const tabId = sender.tab?.id;
    if (tabId === undefined) return { closed: false };
    try {
      await browser.tabs.remove(tabId);
      return { closed: true };
    } catch {
      return { closed: false };
    }
  }
  if (record.type === 'blocked.context') {
    const flowId = typeof record.flowId === 'string' ? record.flowId : '';
    const match = flowId ? flows.find((flow) => flow.id === flowId) : undefined;
    return {
      ruleTitle: match?.title?.trim() ?? '',
      connected: transportUp(),
    };
  }
  if (record.type === 'popup.network') {
    const action = typeof record.action === 'string' ? record.action : 'status';
    const upstreamId = typeof record.upstreamId === 'string' ? record.upstreamId : '';
    const route = typeof record.route === 'string' ? record.route : '';
    const result = await new Promise<{
      ok: boolean;
      reason: string;
      running: boolean;
      activeUpstreamId: string;
      servers: Array<{ id: string; name: string }>;
    }>((resolve) => {
      const waiter = (value: {
        ok: boolean;
        reason: string;
        running: boolean;
        activeUpstreamId: string;
        servers: Array<{ id: string; name: string }>;
      }) => {
        clearTimeout(timer);
        resolve(value);
      };
      const timer = setTimeout(() => {
        const index = networkWaiters.indexOf(waiter);
        if (index >= 0) networkWaiters.splice(index, 1);
        resolve({
          ok: false,
          reason: 'Lock-In did not answer.',
          running: false,
          activeUpstreamId: '',
          servers: [],
        });
      }, 4000);
      networkWaiters.push(waiter);
      send(networkControlMessage(action, upstreamId, route));
    });
    return result;
  }
  if (record.type === 'popup.status') {
    let privateAllowed = false;
    try {
      if (typeof browser.extension?.isAllowedIncognitoAccess === 'function') {
        privateAllowed = await browser.extension.isAllowedIncognitoAccess();
      }
    } catch {
      privateAllowed = false;
    }
    return {
      connected: transportUp(),
      transport: nativePort !== null ? 'desktop' : socket !== null ? 'android' : 'offline',
      ruleCount: flows.length,
      forceSafeSearch,
      youtubeRestrictedMode,
      privateAllowed,
      version: browser.runtime.getManifest().version,
    };
  }
  if (record.type === 'pageActions.get') {
    await policyReady;
    if (sender.frameId !== undefined && sender.frameId !== 0) {
      return { actions: [], packs: [] };
    }
    const origin = originFromSender(sender);
    if (!origin) return { actions: [], packs: [] };
    const actions = filterActionsForOrigin([...pageActions.values()], origin).map((a) =>
      toJson(PageActionSchema, a),
    );
    const packs = webAppPacks.map((p) => toJson(WebAppPackSchema, p));
    return { actions, packs };
  }
  if (record.type === 'appSignal.report' && typeof record.extensionId === 'string') {
    send(
      appSignalReportMessage(
        record.extensionId,
        typeof record.signalPrefix === 'string' ? record.signalPrefix : '',
        Boolean(record.active),
        typeof record.target === 'string' ? record.target : '',
        Number(record.elapsedMs) || 0,
        Date.now(),
      ),
    );
    return { ok: true };
  }
  if (record.type === 'pageActions.status' && typeof record.actionId === 'string') {
    const report = createActionStatusReport(
      record.actionId,
      Boolean(record.supported),
      typeof record.error === 'string' ? record.error : undefined,
    );
    send(actionStatusReportMessage(report));
    return { ok: true };
  }
  if (record.type === 'private.check') {
    // Content script asking if it's in a private window
    return {
      isPrivate:
        (sender as Browser.runtime.MessageSender & { incognito?: boolean }).incognito ?? false,
    };
  }
  return undefined;
}

function recheckTarget(url: unknown, tabId: number | undefined): string {
  if (typeof url === 'string' && /^https?:\/\//i.test(url)) return url;
  if (tabId === undefined) return '';
  return lastUrlByTab.get(tabId) ?? '';
}

function policyFromJson(value: unknown): PolicyPush | null {
  if (typeof value !== 'object' || value === null) return null;
  try {
    return fromJson(PolicyPushSchema, value as JsonValue);
  } catch {
    return null;
  }
}

function logExtension(event: string, fields: Record<string, string | number | boolean> = {}): void {
  const details = Object.entries(fields)
    .map(([key, value]) => `${key}=${String(value).replace(/\s+/g, '_')}`)
    .join(' ');
  console.info(`LOCKIN_EXTENSION ${event}${details ? ` ${details}` : ''}`);
}

function safeDiagnostic(value: string): string {
  return value.slice(0, 120).replace(/\s+/g, '_') || 'none';
}

function errorName(error: unknown): string {
  return error instanceof Error ? error.name : typeof error;
}

function stopHeartbeat(): void {
  if (!heartbeatTimer) return;
  clearInterval(heartbeatTimer);
  heartbeatTimer = null;
}

function failPending(): void {
  for (const resolve of pending.values()) resolve(null);
  pending.clear();
}

function disconnectNative(): void {
  if (!nativePort) return;
  try {
    nativePort.disconnect();
  } catch {
    /* already gone */
  }
  nativePort = null;
}

function closeSocket(): void {
  if (!socket) return;
  const current = socket;
  socket = null;
  current.onclose = null;
  try {
    current.close();
  } catch {
    /* already gone */
  }
}
