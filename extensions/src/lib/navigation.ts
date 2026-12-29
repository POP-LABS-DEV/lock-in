type PendingNavigation = { url: string; token: number };

/** Deduplicates overlapping top-level page checks and discards stale verdicts. */
export class NavigationChecks {
  private nextToken = 0;
  private readonly pending = new Map<number, PendingNavigation>();

  begin(tabId: number, url: string, force = false): number | null {
    if (!force && this.pending.get(tabId)?.url === url) return null;
    this.nextToken += 1;
    this.pending.set(tabId, { url, token: this.nextToken });
    return this.nextToken;
  }

  isCurrent(tabId: number, token: number): boolean {
    return this.pending.get(tabId)?.token === token;
  }

  finish(tabId: number, token: number): void {
    if (this.isCurrent(tabId, token)) this.pending.delete(tabId);
  }

  invalidate(tabId: number): void {
    this.pending.delete(tabId);
  }
}
