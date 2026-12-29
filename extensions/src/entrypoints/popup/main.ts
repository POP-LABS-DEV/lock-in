import { sanitizedHost } from '../../lib/wire';

async function loadStatus(): Promise<void> {
  const verEl = document.getElementById('ver');
  const connPill = document.getElementById('conn-pill');
  const connText = document.getElementById('conn-text');
  const tabHost = document.getElementById('tab-host');
  const tabTag = document.getElementById('tab-tag');
  const rulesVal = document.getElementById('rules-val');
  const privateVal = document.getElementById('private-val');
  const safeVal = document.getElementById('safe-val');
  const ytVal = document.getElementById('yt-val');
  const transportLabel = document.getElementById('transport-label');

  try {
    const [tab] = await browser.tabs.query({ active: true, currentWindow: true });
    const url = tab?.url ?? '';
    if (url.startsWith(browser.runtime.getURL('/blocked.html'))) {
      const host = new URL(url).searchParams.get('host') || 'Blocked page';
      if (tabHost) tabHost.textContent = host;
      if (tabTag) tabTag.textContent = 'Blocked';
    } else {
      const host = sanitizedHost(url);
      if (tabHost) tabHost.textContent = host || 'Browser page';
      if (tabTag) tabTag.textContent = host ? 'Protected' : 'Browser';
    }
  } catch {
    /* ignore tab query failure */
  }

  try {
    const status = await browser.runtime.sendMessage({ type: 'popup.status' });
    if (!status || typeof status !== 'object') return;
    if (verEl && typeof status.version === 'string') {
      verEl.textContent = `v${status.version}`;
    }
    const connected = Boolean(status.connected);
    if (connPill) connPill.dataset.state = connected ? 'ok' : 'warn';
    if (connText) connText.textContent = connected ? 'Connected' : 'Offline';
    if (rulesVal && typeof status.ruleCount === 'number') {
      rulesVal.textContent = String(status.ruleCount);
    }
    if (privateVal) {
      const allowed = Boolean(status.privateAllowed);
      privateVal.textContent = allowed ? 'On' : 'Turn on';
      privateVal.className = `tile-v ${allowed ? 'ok' : 'warn'}`;
    }
    if (safeVal) {
      safeVal.textContent = status.forceSafeSearch ? 'On' : 'Off';
    }
    if (ytVal) {
      ytVal.textContent = status.youtubeRestrictedMode ? 'Restricted' : 'Off';
    }
    if (transportLabel) {
      transportLabel.textContent =
        status.transport === 'desktop'
          ? 'Desktop app'
          : status.transport === 'android'
            ? 'Phone app'
            : 'Reconnecting…';
    }
  } catch {
    if (connPill) connPill.dataset.state = 'warn';
    if (connText) connText.textContent = 'Unavailable';
  }
}

type NetworkStatus = {
  ok?: boolean;
  reason?: string;
  running?: boolean;
  activeUpstreamId?: string;
  servers?: Array<{ id: string; name: string }>;
};

async function networkCall(action: string, upstreamId = '', route = ''): Promise<NetworkStatus> {
  const status = await browser.runtime.sendMessage({
    type: 'popup.network',
    action,
    upstreamId,
    route,
  });
  return status && typeof status === 'object' ? (status as NetworkStatus) : {};
}

function renderNetwork(status: NetworkStatus): void {
  const netVal = document.getElementById('net-val');
  const servers = document.getElementById('net-servers');
  if (netVal) {
    if (status.ok === false && status.reason) {
      netVal.textContent = status.reason;
    } else if (status.running) {
      const active = (status.servers ?? []).find((server) => server.id === status.activeUpstreamId);
      netVal.textContent = status.activeUpstreamId
        ? `On · ${active?.name || status.activeUpstreamId}`
        : 'On · Direct';
    } else {
      netVal.textContent = 'Off';
    }
  }
  if (!servers) return;
  servers.replaceChildren();
  for (const server of status.servers ?? []) {
    const button = document.createElement('button');
    button.type = 'button';
    button.textContent = server.name || server.id;
    button.addEventListener('click', () => {
      void networkCall('activate', server.id).then(renderNetwork);
    });
    servers.append(button);
  }
}

async function loadNetwork(): Promise<void> {
  renderNetwork(await networkCall('status'));
}

document.getElementById('net-start')?.addEventListener('click', () => {
  void networkCall('start').then(renderNetwork);
});
document.getElementById('net-direct')?.addEventListener('click', () => {
  void networkCall('direct').then(renderNetwork);
});
document.getElementById('net-open')?.addEventListener('click', () => {
  void networkCall('open', '', '/network');
});
document.getElementById('net-stop')?.addEventListener('click', () => {
  void networkCall('open', '', '/network');
});
document.getElementById('net-except')?.addEventListener('click', () => {
  void networkCall('open', '', '/network/blocked');
});

void loadStatus();
void loadNetwork();
