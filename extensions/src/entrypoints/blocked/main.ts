import { sanitizedHost } from '../../lib/wire';

const params = new URLSearchParams(location.search);
const headline = params.get('headline') || 'This site is blocked.';
const detail = params.get('detail') || '';
const nextLine = params.get('next') || '';
const instead = params.get('instead') || '';
const flowId = params.get('flow') || '';
const cause = params.get('cause') || '';
const initialRule = params.get('rule') || '';
const targetUrl = params.get('url') || '';
const rawHost = params.get('host') || sanitizedHost(targetUrl);
const displayHost = rawHost.replace(/^www\./i, '').toLowerCase();
const endsAtMs = Number(params.get('endsAt') || '0');

const isStrictCause = cause === 'keyword' || cause === 'screen';
document.body.dataset.tone = isStrictCause ? 'danger' : 'accent';

const headlineEl = document.getElementById('headline');
const detailEl = document.getElementById('detail');
const topPillText = document.getElementById('top-pill-text');
const causePill = document.getElementById('cause-pill');
const hostChip = document.getElementById('host-chip');
const hostText = document.getElementById('host-text');
const iconLock = document.getElementById('icon-lock');
const iconShield = document.getElementById('icon-shield');
const schedulePanel = document.getElementById('schedule-panel');
const scheduleLabel = document.getElementById('schedule-label');
const scheduleDelta = document.getElementById('schedule-delta');
const notePanel = document.getElementById('note-panel');
const noteText = document.getElementById('note-text');
const liveClock = document.getElementById('live-clock');
const statusToast = document.getElementById('status-toast');
const detailRule = document.getElementById('detail-rule');
const detailSurface = document.getElementById('detail-surface');
const detailHostRow = document.getElementById('detail-host-row');
const detailHost = document.getElementById('detail-host');

if (headlineEl) headlineEl.textContent = headline;
if (detailEl && detail) {
  detailEl.textContent = detail;
  detailEl.hidden = false;
}

if (isStrictCause) {
  if (iconLock) iconLock.hidden = true;
  if (iconShield) iconShield.hidden = false;
}

if (displayHost && hostChip && hostText) {
  hostText.textContent = displayHost;
  hostChip.hidden = false;
  document.title = `Blocked · ${displayHost}`;
} else {
  document.title = 'Blocked · Lock-In';
}

const causeText =
  cause === 'screen' ? 'Screen Check' : cause === 'keyword' ? 'Keyword filter' : 'Site blocked';
if (causePill) causePill.textContent = causeText;

function applyRuleTitle(ruleTitle: string): void {
  const cleanTitle = ruleTitle.trim();
  if (topPillText) {
    topPillText.textContent = cleanTitle || causeText;
  }
  if (detailRule) {
    if (cleanTitle && flowId) {
      detailRule.textContent = `${cleanTitle} (${flowId})`;
    } else {
      detailRule.textContent = cleanTitle || flowId || 'Active rule';
    }
  }
}

applyRuleTitle(initialRule);

if (detailSurface) {
  detailSurface.textContent =
    cause === 'screen'
      ? 'Browser extension · Screen Check'
      : cause === 'keyword'
        ? 'Browser extension · Keyword filter'
        : 'Browser extension · Site rule';
}

if (displayHost && detailHostRow && detailHost) {
  detailHost.textContent = displayHost;
  detailHostRow.hidden = false;
}

if (instead && notePanel && noteText) {
  noteText.textContent = instead;
  notePanel.hidden = false;
}

function formatClock(now: Date): string {
  return now.toLocaleTimeString([], { hour: 'numeric', minute: '2-digit' });
}

function formatRemaining(ms: number): string {
  if (ms <= 0) return 'Ends now';
  const totalMin = Math.ceil(ms / 60_000);
  const hours = Math.floor(totalMin / 60);
  const mins = totalMin % 60;
  if (hours > 0 && mins > 0) return `in ${hours}h ${mins}m`;
  if (hours > 0) return `in ${hours}h`;
  return `in ${mins}m`;
}

function updateTimeDisplays(): void {
  const now = new Date();
  if (liveClock) liveClock.textContent = formatClock(now);
  if (schedulePanel && scheduleLabel && scheduleDelta) {
    if (Number.isFinite(endsAtMs) && endsAtMs > 0) {
      const endDate = new Date(endsAtMs);
      const remaining = endsAtMs - now.getTime();
      scheduleLabel.textContent = nextLine || `Opens again at ${formatClock(endDate)}`;
      scheduleDelta.textContent = formatRemaining(remaining);
      schedulePanel.hidden = false;
    } else if (nextLine) {
      scheduleLabel.textContent = nextLine;
      scheduleDelta.textContent = isStrictCause ? 'Stays blocked' : 'Active';
      schedulePanel.hidden = false;
    }
  }
}

updateTimeDisplays();
setInterval(updateTimeDisplays, 30_000);

let toastTimer: ReturnType<typeof setTimeout> | null = null;
function showToast(message: string): void {
  if (!statusToast) return;
  statusToast.textContent = message;
  statusToast.hidden = false;
  if (toastTimer !== null) clearTimeout(toastTimer);
  toastTimer = setTimeout(() => {
    statusToast.hidden = true;
  }, 4500);
}

let leaving = false;
const safeTargetUrl = /^https?:\/\//i.test(targetUrl) ? targetUrl : '';
const recheckTargetUrl = safeTargetUrl || (displayHost ? `https://${displayHost}/` : '');
const TRANSIENT_RECHECK_DELAYS_MS = [1000, 2000, 4000];
let transientRecheckAttempt = 0;
let transientRecheckTimer: ReturnType<typeof setTimeout> | null = null;

async function runRecheck(manual: boolean): Promise<void> {
  if (transientRecheckTimer !== null) {
    clearTimeout(transientRecheckTimer);
    transientRecheckTimer = null;
  }
  if (isStrictCause) {
    if (manual) {
      showToast(
        cause === 'screen'
          ? 'This stays blocked under your Screen Check rule. Close this tab or go back.'
          : 'This stays blocked under your keyword rule. Close this tab or search for something else.',
      );
    }
    return;
  }
  const btn = document.getElementById('btn-recheck') as HTMLButtonElement | null;
  const label = document.getElementById('recheck-label');
  if (manual && btn && label) {
    btn.disabled = true;
    label.textContent = 'Checking…';
  }
  try {
    const result = await browser.runtime.sendMessage({
      type: 'blocked.recheck',
      url: recheckTargetUrl,
      cause,
    });
    if (
      result &&
      typeof result === 'object' &&
      'unblocked' in result &&
      result.unblocked &&
      'redirectUrl' in result &&
      typeof result.redirectUrl === 'string' &&
      /^https?:\/\//i.test(result.redirectUrl)
    ) {
      leaving = true;
      location.replace(result.redirectUrl);
      return;
    }
    if (
      !manual &&
      result &&
      typeof result === 'object' &&
      'transient' in result &&
      result.transient === true &&
      transientRecheckAttempt < TRANSIENT_RECHECK_DELAYS_MS.length
    ) {
      const delayMs = TRANSIENT_RECHECK_DELAYS_MS[transientRecheckAttempt];
      transientRecheckAttempt += 1;
      transientRecheckTimer = setTimeout(() => {
        transientRecheckTimer = null;
        void runRecheck(false);
      }, delayMs);
      return;
    }
    if (manual) {
      const ruleName =
        result &&
        typeof result === 'object' &&
        'ruleTitle' in result &&
        typeof result.ruleTitle === 'string' &&
        result.ruleTitle
          ? result.ruleTitle
          : topPillText?.textContent || 'This rule';
      showToast(`Still blocked — ${ruleName} is active.`);
    }
  } catch {
    if (manual) showToast('Still blocked. Try again after this rule ends.');
  } finally {
    if (manual && btn && label) {
      btn.disabled = false;
      label.textContent = 'Check again';
    }
  }
}

// Fetch rule title from background for static DNR redirects that only carry flowId.
if (!initialRule && flowId) {
  void browser.runtime
    .sendMessage({ type: 'blocked.context', flowId })
    .then((ctx) => {
      if (
        ctx &&
        typeof ctx === 'object' &&
        'ruleTitle' in ctx &&
        typeof ctx.ruleTitle === 'string'
      ) {
        if (ctx.ruleTitle) applyRuleTitle(ctx.ruleTitle);
      }
    })
    .catch(() => {
      /* keep fallback title */
    });
}

// Automatic recheck on load (skipped for sticky keyword/screen blocks).
if (!isStrictCause) {
  void runRecheck(false);
}

// Real button handlers
document.getElementById('btn-close-tab')?.addEventListener('click', () => {
  void browser.runtime
    .sendMessage({ type: 'blocked.closeTab' })
    .then((res) => {
      if (res && typeof res === 'object' && 'closed' in res && res.closed) return;
      window.close();
      showToast('Close this tab in your browser.');
    })
    .catch(() => {
      window.close();
      showToast('Close this tab in your browser.');
    });
});

document.getElementById('btn-request-unlock')?.addEventListener('click', () => {
  showToast('Open Lock-In → Buddy to request a temporary unlock.');
});

document.getElementById('btn-recheck')?.addEventListener('click', () => {
  void runRecheck(true);
});

document.getElementById('btn-back-safe')?.addEventListener('click', () => {
  if (history.length > 1) {
    history.back();
  } else {
    void browser.runtime.sendMessage({ type: 'blocked.closeTab' }).catch(() => {
      window.close();
    });
  }
});

const detailsBtn = document.getElementById('btn-details');
const detailsDrawer = document.getElementById('source-drawer');
const detailsChevron = document.getElementById('details-chevron');
detailsBtn?.addEventListener('click', () => {
  if (!detailsDrawer) return;
  const nextOpen = detailsDrawer.hidden;
  detailsDrawer.hidden = !nextOpen;
  detailsBtn.setAttribute('aria-expanded', String(nextOpen));
  if (detailsChevron) {
    detailsChevron.style.transform = nextOpen ? 'rotate(180deg)' : '';
  }
});

// Keep history pinned so browser Back/bfcache cannot reveal the blocked page.
const blockedUrl = location.href;
try {
  history.replaceState({ lockinBlocked: true }, '', blockedUrl);
} catch {
  /* ignore */
}

window.addEventListener('pageshow', (event) => {
  if (leaving || !event.persisted) return;
  location.replace(blockedUrl);
});

window.addEventListener('popstate', () => {
  if (leaving) return;
  if (location.href !== blockedUrl) location.replace(blockedUrl);
});
