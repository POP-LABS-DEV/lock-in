let cover: HTMLElement | null = null;
let title: HTMLElement | null = null;
let modal: HTMLDialogElement | null = null;
let coverActive = false;
let activeHeadline = '';
let coverObserver: MutationObserver | null = null;
let reattachScheduled = false;
let reattachBurstCount = 0;
let reattachWindowStart = 0;

function ensureCoverObserver(): void {
  if (coverObserver || typeof MutationObserver === 'undefined' || !document.documentElement) return;
  coverObserver = new MutationObserver(() => {
    if (!coverActive || reattachScheduled) return;
    if (cover?.isConnected && title) return;
    const now = Date.now();
    if (now - reattachWindowStart > 100) {
      reattachWindowStart = now;
      reattachBurstCount = 0;
    }
    reattachBurstCount += 1;
    if (reattachBurstCount <= 5) {
      showNightCover(activeHeadline);
      return;
    }
    reattachScheduled = true;
    setTimeout(() => {
      reattachScheduled = false;
      if (!coverActive || (cover?.isConnected && title)) return;
      showNightCover(activeHeadline);
    }, 16);
  });
  coverObserver.observe(document.documentElement, { childList: true });
}

/** Covers the tab in place; no navigation, reload, or removal of page elements. */
export function showNightCover(headline: string): void {
  coverActive = true;
  activeHeadline = headline;
  ensureCoverObserver();
  if (cover?.isConnected && title) {
    title.textContent = headline;
    return;
  }
  cover = document.createElement('div');
  cover.style.cssText = 'all:initial!important;display:block!important;';
  const shadow = cover.attachShadow({ mode: 'closed' });
  const dialog = document.createElement('dialog');
  modal = dialog;
  dialog.style.cssText =
    'background:#1a1b1e;color:#f5f2eb;border:1px solid #554b43;' +
    'border-radius:16px;padding:24px;max-width:min(440px,85vw);font:16px system-ui;';
  const style = document.createElement('style');
  style.textContent =
    'dialog::backdrop{background:#111214!important}' +
    'button{background:#e8c4a2;color:#111214;border:0;border-radius:8px;' +
    'font:inherit;padding:8px 14px;cursor:pointer;margin:8px 8px 0 0}';
  title = document.createElement('h2');
  title.textContent = headline;
  const goBack = document.createElement('button');
  goBack.textContent = 'Go back';
  goBack.onclick = () => {
    void browser.runtime.sendMessage({ type: 'night.goBack' }).catch(() => undefined);
  };
  const open = document.createElement('button');
  open.textContent = 'Open Lock-In';
  open.onclick = () => {
    void browser.runtime.sendMessage({ type: 'night.open' }).catch(() => undefined);
  };
  dialog.addEventListener('cancel', (event) => event.preventDefault());
  dialog.append(title, goBack, open);
  shadow.append(style, dialog);
  document.documentElement.append(cover);
  if (!dialog.open) dialog.showModal();
}

export function clearNightCover(): void {
  coverActive = false;
  activeHeadline = '';
  reattachScheduled = false;
  coverObserver?.disconnect();
  coverObserver = null;
  modal?.close();
  cover?.remove();
  cover = null;
  title = null;
  modal = null;
}
