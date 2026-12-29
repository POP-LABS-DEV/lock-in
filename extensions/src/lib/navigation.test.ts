import { describe, expect, it } from 'vitest';
import { NavigationChecks } from './navigation';

describe('top-level navigation checks', () => {
  it('deduplicates overlapping checks for the same tab and URL', () => {
    const checks = new NavigationChecks();
    const first = checks.begin(1, 'https://youtube.com/') ?? -1;

    expect(first).toBeGreaterThan(0);
    expect(checks.begin(1, 'https://youtube.com/')).toBeNull();
    expect(checks.isCurrent(1, first)).toBe(true);
  });

  it('ignores an older verdict after the tab starts another navigation', () => {
    const checks = new NavigationChecks();
    const youtube = checks.begin(1, 'https://youtube.com/') ?? -1;
    const example = checks.begin(1, 'https://example.com/') ?? -1;

    expect(youtube).toBeGreaterThan(0);
    expect(example).toBeGreaterThan(0);
    expect(checks.isCurrent(1, youtube)).toBe(false);
    expect(checks.isCurrent(1, example)).toBe(true);
  });

  it('lets a Night recheck replace an in-flight verdict for the same tab and URL', () => {
    const checks = new NavigationChecks();
    const url = 'https://example.com/';
    const old = checks.begin(1, url) ?? -1;
    const recheck = checks.begin(1, url, true) ?? -1;
    expect(checks.isCurrent(1, old)).toBe(false);
    checks.finish(1, old);
    expect(checks.isCurrent(1, recheck)).toBe(true);
  });

  it('drops pending checks when the tab leaves web navigation or closes', () => {
    const checks = new NavigationChecks();
    const pending = checks.begin(1, 'https://youtube.com/') ?? -1;
    expect(pending).toBeGreaterThan(0);

    checks.invalidate(1);

    expect(checks.isCurrent(1, pending)).toBe(false);
    expect(checks.begin(1, 'https://youtube.com/')).not.toBeNull();
  });
});
