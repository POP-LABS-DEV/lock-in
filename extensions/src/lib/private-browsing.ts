/**
 * Private browsing detection and permission checking.
 * Firefox requires explicit user grant for "Run in private windows".
 * Chrome uses "Allow in incognito" in extension details.
 * Both use MV3 incognito: 'spanning' (shared background, isolated content script storage).
 */

export async function isPrivateBrowsingSupported(): Promise<boolean> {
  // All modern browsers support private browsing APIs
  // The API exists on both Chrome and Firefox
  return typeof browser.extension?.isAllowedIncognitoAccess === 'function';
}

export async function isPrivateBrowsingGranted(): Promise<boolean> {
  // Firefox: browser.extension.isAllowedIncognitoAccess() returns true if user granted permission
  // Chrome: check if we're running in an incognito context or have incognito access
  if (typeof browser.extension?.isAllowedIncognitoAccess === 'function') {
    try {
      return await browser.extension.isAllowedIncognitoAccess();
    } catch {
      // Firefox may throw if not supported or context invalid
      return false;
    }
  }

  // Chrome fallback: check if background page is in incognito context
  // In MV3 with 'spanning', the service worker is shared, so we can't directly check
  // But we can infer from runtime API
  if (typeof browser.runtime?.getBackgroundPage === 'function') {
    try {
      const bg = await browser.runtime.getBackgroundPage();
      const bgWithChrome = bg as { chrome?: { runtime?: { inIncognitoContext?: boolean } } };
      if (bgWithChrome.chrome?.runtime?.inIncognitoContext !== undefined) {
        return bgWithChrome.chrome.runtime.inIncognitoContext;
      }
    } catch {
      // getBackgroundPage deprecated in MV3
    }
  }

  // Default: assume not granted (safe default)
  return false;
}

export async function detectPrivateBrowsingCapability(): Promise<{
  supported: boolean;
  granted: boolean;
}> {
  const supported = await isPrivateBrowsingSupported();
  const granted = supported ? await isPrivateBrowsingGranted() : false;
  return { supported, granted };
}

// Listen for permission changes (Firefox fires this when user toggles "Run in private windows")
export function onPrivateBrowsingPermissionChange(
  callback: (granted: boolean) => void,
): (() => void) | null {
  if (typeof browser.management?.onEnabled?.addListener === 'function') {
    const listener = async () => {
      const granted = await isPrivateBrowsingGranted();
      callback(granted);
    };
    browser.management.onEnabled.addListener(listener);
    browser.management.onDisabled.addListener(listener);
    return () => {
      browser.management.onEnabled.removeListener(listener);
      browser.management.onDisabled.removeListener(listener);
    };
  }

  // Firefox also supports runtime.onMessage for private window checks
  // We'll handle that in the background message listener
  return null;
}

// Check if current context is a private/incognito window
export function isInPrivateContext(): boolean {
  // In content scripts, we can check window properties
  // In background (service worker), this isn't directly available
  if (typeof window !== 'undefined') {
    // Firefox private windows have specific characteristics
    try {
      // This works in Firefox content scripts
      return browser.extension.inIncognitoContext ?? false;
    } catch {
      // Not available or not Firefox
    }

    // Chrome: check for incognito-specific storage behavior
    // Not reliable in content script, better to ask background
  }
  return false;
}

// Request private browsing permission (Firefox only - opens extension settings)
export async function requestPrivateBrowsingPermission(): Promise<boolean> {
  if (typeof browser.runtime?.openOptionsPage === 'function') {
    await browser.runtime.openOptionsPage();
    // User must manually toggle the setting, we can't detect when they return
    // Caller should re-check isPrivateBrowsingGranted() later
    return true;
  }
  return false;
}
