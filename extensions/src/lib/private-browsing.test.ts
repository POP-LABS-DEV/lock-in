import { beforeEach, describe, expect, it, vi } from 'vitest';
import {
  detectPrivateBrowsingCapability,
  isPrivateBrowsingGranted,
  isPrivateBrowsingSupported,
  onPrivateBrowsingPermissionChange,
  requestPrivateBrowsingPermission,
} from './private-browsing';

describe('private browsing detection', () => {
  beforeEach(() => {
    vi.resetAllMocks();
    vi.stubGlobal('browser', {
      extension: {},
      runtime: {
        openOptionsPage: vi.fn().mockResolvedValue(undefined),
      },
      management: {
        onEnabled: { addListener: vi.fn(), removeListener: vi.fn() },
        onDisabled: { addListener: vi.fn(), removeListener: vi.fn() },
      },
      storage: {
        local: {
          get: vi.fn().mockResolvedValue({}),
          set: vi.fn().mockResolvedValue(undefined),
          remove: vi.fn().mockResolvedValue(undefined),
        },
      },
    });
  });

  describe('isPrivateBrowsingSupported', () => {
    it('returns true when Firefox API is available', async () => {
      vi.stubGlobal('browser', {
        extension: {
          isAllowedIncognitoAccess: vi.fn().mockResolvedValue(true),
        },
      });
      expect(await isPrivateBrowsingSupported()).toBe(true);
    });

    it('returns false when API is not available', async () => {
      vi.stubGlobal('browser', { extension: {} });
      expect(await isPrivateBrowsingSupported()).toBe(false);
    });
  });

  describe('isPrivateBrowsingGranted', () => {
    it('returns true when Firefox grants permission', async () => {
      vi.stubGlobal('browser', {
        extension: {
          isAllowedIncognitoAccess: vi.fn().mockResolvedValue(true),
        },
      });
      expect(await isPrivateBrowsingGranted()).toBe(true);
    });

    it('returns false when Firefox denies permission', async () => {
      vi.stubGlobal('browser', {
        extension: {
          isAllowedIncognitoAccess: vi.fn().mockResolvedValue(false),
        },
      });
      expect(await isPrivateBrowsingGranted()).toBe(false);
    });

    it('returns false when Firefox API throws', async () => {
      vi.stubGlobal('browser', {
        extension: {
          isAllowedIncognitoAccess: vi.fn().mockRejectedValue(new Error('not supported')),
        },
      });
      expect(await isPrivateBrowsingGranted()).toBe(false);
    });

    it('falls back to Chrome getBackgroundPage check', async () => {
      vi.stubGlobal('browser', {
        extension: {},
        runtime: {
          getBackgroundPage: vi.fn().mockResolvedValue({
            chrome: { runtime: { inIncognitoContext: true } },
          }),
        },
      });
      expect(await isPrivateBrowsingGranted()).toBe(true);
    });

    it('returns false when Chrome fallback not available', async () => {
      vi.stubGlobal('browser', {
        extension: {},
        runtime: {
          getBackgroundPage: vi.fn().mockRejectedValue(new Error('MV3')),
        },
      });
      expect(await isPrivateBrowsingGranted()).toBe(false);
    });
  });

  describe('detectPrivateBrowsingCapability', () => {
    it('returns supported and granted when both true', async () => {
      vi.stubGlobal('browser', {
        extension: {
          isAllowedIncognitoAccess: vi.fn().mockResolvedValue(true),
        },
      });
      const result = await detectPrivateBrowsingCapability();
      expect(result).toEqual({ supported: true, granted: true });
    });

    it('returns supported but not granted', async () => {
      vi.stubGlobal('browser', {
        extension: {
          isAllowedIncognitoAccess: vi.fn().mockResolvedValue(false),
        },
      });
      const result = await detectPrivateBrowsingCapability();
      expect(result).toEqual({ supported: true, granted: false });
    });

    it('returns not supported', async () => {
      vi.stubGlobal('browser', { extension: {} });
      const result = await detectPrivateBrowsingCapability();
      expect(result).toEqual({ supported: false, granted: false });
    });
  });

  describe('onPrivateBrowsingPermissionChange', () => {
    it('registers listeners when management API available', () => {
      const callback = vi.fn();
      const cleanup = onPrivateBrowsingPermissionChange(callback);
      expect(cleanup).not.toBeNull();
      expect(browser.management.onEnabled.addListener).toHaveBeenCalled();
      expect(browser.management.onDisabled.addListener).toHaveBeenCalled();
      cleanup?.();
      expect(browser.management.onEnabled.removeListener).toHaveBeenCalled();
      expect(browser.management.onDisabled.removeListener).toHaveBeenCalled();
    });

    it('returns null when management API not available', () => {
      vi.stubGlobal('browser', { management: {} });
      const cleanup = onPrivateBrowsingPermissionChange(vi.fn());
      expect(cleanup).toBeNull();
    });
  });

  describe('requestPrivateBrowsingPermission', () => {
    it('opens options page and returns true', async () => {
      vi.stubGlobal('browser', {
        runtime: { openOptionsPage: vi.fn().mockResolvedValue(undefined) },
      });
      expect(await requestPrivateBrowsingPermission()).toBe(true);
      expect(browser.runtime.openOptionsPage).toHaveBeenCalled();
    });

    it('returns false when openOptionsPage not available', async () => {
      vi.stubGlobal('browser', { runtime: {} });
      expect(await requestPrivateBrowsingPermission()).toBe(false);
    });
  });
});
