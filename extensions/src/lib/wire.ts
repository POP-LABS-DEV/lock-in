import type { JsonValue } from '@bufbuild/protobuf';
import { create, fromBinary, fromJson, toBinary, toJson } from '@bufbuild/protobuf';
import {
  type ActionStatusReport,
  AppSignalReportSchema,
  BrowserHeartbeatSchema,
  type CapabilityReport,
  type ExtensionToHost,
  ExtensionToHostSchema,
  FrontendDetectedSchema,
  type HostToExtension,
  HostToExtensionSchema,
  PageBlockResultSchema,
  PageCheckSchema,
  PageUsageSchema,
  PolicyPullSchema,
  ScreenBlockRequestSchema,
  type ScreenBlockResult,
  ScreenBlockResultSchema,
  type ViewportCaptureResult,
  ViewportCaptureResultSchema,
  type WebAppPack,
} from '../gen/lockin/browser/v1/wire_pb';
import { SelectorRefSchema } from '../gen/lockin/extension/v1/selector_pb';
import type { Verdict } from '../gen/lockin/policy/v1/verdict_pb';
import { Decision } from '../gen/lockin/policy/v1/verdict_pb';
import { type PackSelectorHit, resolvePackRedirectUrl } from './web-packs';

export const NATIVE_HOST = 'dev.lockin.v2.native_host';
export const PAGE_CHECK_TIMEOUT_MS = 2000;
export const PAGE_CHECK_ATTEMPTS = 2;
export const HEARTBEAT_FALLBACK_SECONDS = 5;

export function reconnectDelayMs(attempt: number, baseMs = 1000, maxMs = 30000): number {
  const exp = Math.min(Math.max(0, attempt), 8);
  return Math.min(maxMs, baseMs * 2 ** exp);
}

export function encodeNative(message: ExtensionToHost): JsonValue {
  return toJson(ExtensionToHostSchema, message);
}

export function decodeNative(value: unknown): HostToExtension | null {
  if (typeof value !== 'object' || value === null) return null;
  try {
    return fromJson(HostToExtensionSchema, value as JsonValue);
  } catch {
    return null;
  }
}

export function encodeSocket(message: ExtensionToHost): Uint8Array {
  return toBinary(ExtensionToHostSchema, message);
}

export function decodeSocket(bytes: Uint8Array): HostToExtension | null {
  try {
    return fromBinary(HostToExtensionSchema, bytes);
  } catch {
    return null;
  }
}

export function heartbeatMessage(nonce: bigint): ExtensionToHost {
  return create(ExtensionToHostSchema, {
    requestId: 'heartbeat',
    kind: { case: 'heartbeat', value: create(BrowserHeartbeatSchema, { nonce }) },
  });
}

export function policyPullMessage(sinceRevision: bigint): ExtensionToHost {
  return create(ExtensionToHostSchema, {
    requestId: 'policy',
    kind: { case: 'policyPull', value: create(PolicyPullSchema, { sinceRevision }) },
  });
}

export function pageCheckMessage(
  url: string,
  tabId: number,
  requestId: string,
  pageSelectors: PackSelectorHit[] = [],
): ExtensionToHost {
  return create(ExtensionToHostSchema, {
    requestId,
    kind: {
      case: 'pageCheck',
      value: create(PageCheckSchema, {
        url,
        tabId,
        topFrame: true,
        pageSelectors: pageSelectors.map((sel) =>
          create(SelectorRefSchema, {
            extensionId: sel.extensionId,
            kind: sel.kind,
            key: sel.key,
          }),
        ),
      }),
    },
  });
}

export function appSignalReportMessage(
  extensionId: string,
  signalPrefix: string,
  active: boolean,
  target: string,
  elapsedMs: number,
  atUnixMs: number,
): ExtensionToHost {
  return create(ExtensionToHostSchema, {
    requestId: 'app-signal',
    kind: {
      case: 'appSignal',
      value: create(AppSignalReportSchema, {
        extensionId,
        signalPrefix,
        active,
        target,
        elapsedMs: BigInt(Math.max(0, Math.round(elapsedMs))),
        atUnixMs: BigInt(Math.max(0, Math.round(atUnixMs))),
      }),
    },
  });
}

export function frontendDetectedMessage(
  url: string,
  host: string,
  serviceId: string,
  frontend: string,
  tabId: number,
  requestId: string,
): ExtensionToHost {
  return create(ExtensionToHostSchema, {
    requestId,
    kind: {
      case: 'frontendDetected',
      value: create(FrontendDetectedSchema, { url, host, serviceId, frontend, tabId }),
    },
  });
}

export function pageBlockResultMessage(
  flowId: string,
  redirected: boolean,
  reason: string,
): ExtensionToHost {
  return create(ExtensionToHostSchema, {
    requestId: 'page-block-result',
    kind: {
      case: 'pageBlockResult',
      value: create(PageBlockResultSchema, { flowId, redirected, reason }),
    },
  });
}

export function usageMessage(
  host: string,
  path: string,
  foregroundMs: number,
  atUnixMs: number,
  isPrivate = false,
): ExtensionToHost {
  return create(ExtensionToHostSchema, {
    requestId: 'usage',
    kind: {
      case: 'usage',
      value: create(PageUsageSchema, {
        host,
        path,
        foregroundMs: BigInt(foregroundMs),
        atUnixMs: BigInt(atUnixMs),
        isPrivate,
      }),
    },
  });
}

export function capabilityReportMessage(report: CapabilityReport): ExtensionToHost {
  return create(ExtensionToHostSchema, {
    requestId: 'capability-report',
    kind: {
      case: 'capabilityReport',
      value: report,
    },
  });
}

export function viewportCaptureResultMessage(
  requestId: string,
  result: ViewportCaptureResult,
): ExtensionToHost {
  return create(ExtensionToHostSchema, {
    requestId,
    kind: {
      case: 'viewportCaptureResult',
      value: result,
    },
  });
}

export function screenBlockRequestMessage(
  requestId: string,
  viewportRequestId: string,
  flowId: string,
  headline: string,
  detail: string,
): HostToExtension {
  return create(HostToExtensionSchema, {
    requestId,
    kind: {
      case: 'screenBlock',
      value: create(ScreenBlockRequestSchema, { viewportRequestId, flowId, headline, detail }),
    },
  });
}

export function screenBlockResultMessage(
  requestId: string,
  result: ScreenBlockResult,
): ExtensionToHost {
  return create(ExtensionToHostSchema, {
    requestId,
    kind: { case: 'screenBlockResult', value: result },
  });
}

export { ScreenBlockResultSchema, ViewportCaptureResultSchema };

export function actionStatusReportMessage(report: ActionStatusReport): ExtensionToHost {
  return create(ExtensionToHostSchema, {
    requestId: 'action-status',
    kind: {
      case: 'actionStatus',
      value: report,
    },
  });
}

export type PageView = {
  shouldBlock: boolean;
  flowId: string;
  headline: string;
  detail: string;
  /** Optional guidance line for when access returns or what happens next. */
  next?: string;
  /** Optional user-written intention / cover note ("what you meant to do"). */
  instead?: string;
  /** Optional rule title from the active policy bundle. */
  ruleTitle?: string;
  /** Optional epoch ms when the current block window or friction ends. */
  endsAtUnixMs?: number;
  /** Optional in-site or target redirect URL (e.g., Instagram DM-only -> /direct/inbox/). */
  redirectUrl?: string;
  /** Keyword hits need sticky blocked.html; URL-only recheck cannot see page text. */
  cause?: 'keyword' | 'screen' | 'night';
};

export function viewFromVerdict(verdict: Verdict, webAppPacks: WebAppPack[] = []): PageView {
  const blocked = verdict.decision === Decision.BLOCK;
  let redirectUrl: string | undefined;
  if (blocked && verdict.step?.action.case === 'redirect') {
    redirectUrl = resolvePackRedirectUrl(webAppPacks, verdict.step.action.value.target);
  }
  const next = verdict.explanation?.next?.trim() || undefined;
  const instead = verdict.intention?.instead?.trim() || undefined;
  const endsAtRaw = Number(verdict.endsAtUnixMs ?? 0n);
  const endsAtUnixMs = Number.isFinite(endsAtRaw) && endsAtRaw > 0 ? endsAtRaw : undefined;
  const night =
    blocked &&
    verdict.flowId.startsWith('night:') &&
    verdict.explanation?.headline.startsWith('Night Contract is on until ');
  return {
    shouldBlock: blocked,
    flowId: verdict.flowId,
    headline: verdict.explanation?.headline || (blocked ? 'Lock-In blocked this page.' : ''),
    detail: verdict.explanation?.detail ?? '',
    ...(next ? { next } : {}),
    ...(instead ? { instead } : {}),
    ...(endsAtUnixMs ? { endsAtUnixMs } : {}),
    ...(redirectUrl ? { redirectUrl } : {}),
    ...(night ? { cause: 'night' } : {}),
  };
}

export function sanitizedHost(targetUrl: string): string {
  try {
    const parsed = new URL(targetUrl);
    if (parsed.protocol !== 'http:' && parsed.protocol !== 'https:') return '';
    return parsed.hostname.replace(/^www\./i, '').toLowerCase();
  } catch {
    return '';
  }
}

export function blockedPageUrl(extensionUrl: string, view: PageView, targetUrl: string): string {
  const url = new URL(extensionUrl);
  if (view.headline) url.searchParams.set('headline', view.headline);
  if (view.detail) url.searchParams.set('detail', view.detail);
  if (view.next) url.searchParams.set('next', view.next);
  if (view.instead) url.searchParams.set('instead', view.instead);
  if (view.ruleTitle) url.searchParams.set('rule', view.ruleTitle);
  if (view.endsAtUnixMs && view.endsAtUnixMs > 0) {
    url.searchParams.set('endsAt', String(Math.floor(view.endsAtUnixMs)));
  }
  if (view.flowId) url.searchParams.set('flow', view.flowId);
  if (view.cause) url.searchParams.set('cause', view.cause);
  const host = sanitizedHost(targetUrl);
  if (host) url.searchParams.set('host', host);
  if (/^https?:\/\//i.test(targetUrl)) url.searchParams.set('url', targetUrl);
  return url.toString();
}

/**
 * A content script may follow a Firefox extension page or a normal redirect.
 * Chromium refuses `chrome-extension:` navigations started by the page and
 * leaves the tab blank; the background moves that tab with `tabs.update`.
 */
export function contentMayNavigateTo(url: string): boolean {
  return url.length > 0 && /^(https?:|moz-extension:)/i.test(url);
}
