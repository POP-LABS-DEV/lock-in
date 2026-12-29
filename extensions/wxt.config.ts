import { defineConfig } from 'wxt';

export default defineConfig({
  srcDir: 'src',
  manifestVersion: 3,
  manifest: ({ browser }) => ({
    name: 'Lock-In',
    short_name: 'Lock-In',
    description:
      'Enforces your Lock-In site rules, schedules, time limits, and content filters across desktop and mobile browsers.',
    ...(browser === 'firefox' ? { developer: { name: 'Lock-In' } } : {}),
    icons: {
      16: 'icon/16.png',
      32: 'icon/32.png',
      48: 'icon/48.png',
      96: 'icon/96.png',
      128: 'icon/128.png',
    },
    permissions: [
      'storage',
      'nativeMessaging',
      'tabs',
      'webNavigation',
      'alarms',
      'declarativeNetRequest',
      'declarativeNetRequestWithHostAccess',
      'management',
      'proxy',
    ],
    host_permissions: ['<all_urls>'],
    content_security_policy: {
      extension_pages:
        "script-src 'self'; object-src 'self'; connect-src 'self' ws://127.0.0.1:8796 ws://localhost:8796",
    },
    incognito: 'spanning',
    web_accessible_resources: [{ resources: ['blocked.html'], matches: ['<all_urls>'] }],
    browser_specific_settings: {
      gecko: {
        id: 'lockin@lockin.dev',
        strict_min_version: '120.0',
        data_collection_permissions: {
          required: ['websiteActivity'],
          optional: [],
        },
      },
    },
    // Chromium only rechecks a force-installed extension when the manifest
    // names an update URL. Firefox updates from the policy install URL.
    ...(browser === 'chrome' ? { update_url: 'http://127.0.0.1:8765/updates.xml' } : {}),
    action: {
      default_title: 'Lock-In — Browser Protection',
      default_icon: {
        16: 'icon/16.png',
        32: 'icon/32.png',
        48: 'icon/48.png',
      },
    },
  }),
});
