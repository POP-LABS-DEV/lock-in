import { create } from '@bufbuild/protobuf';
import { describe, expect, it, vi } from 'vitest';
import { BrowserProxyReportSchema } from '../gen/lockin/browser/v1/wire_pb';
import { proxyControlledByOther, proxyExtensionIds, proxyReportActive } from './proxy-guard';

describe('proxy guard', () => {
  it('lists other enabled proxy add-ons and ignores Lock-In', async () => {
    vi.stubGlobal('browser', {
      runtime: { id: 'lockin@lockin.dev' },
      management: {
        getAll: async () => [
          { id: 'lockin@lockin.dev', enabled: true, permissions: ['proxy'] },
          { id: 'surfshark', enabled: true, permissions: ['proxy', 'storage'] },
          { id: 'ublock', enabled: true, permissions: ['storage'] },
          { id: 'off', enabled: false, permissions: ['proxy'] },
        ],
      },
    });
    await expect(proxyExtensionIds()).resolves.toEqual(['surfshark']);
  });

  it('reports when another add-on owns the proxy', async () => {
    vi.stubGlobal('browser', {
      proxy: {
        settings: {
          get: async () => ({ levelOfControl: 'controlled_by_other_extensions' }),
        },
      },
    });
    await expect(proxyControlledByOther()).resolves.toBe(true);
  });

  it('treats a proxy id or a taken proxy as active', () => {
    expect(
      proxyReportActive(
        create(BrowserProxyReportSchema, {
          proxyExtensionIds: ['surfshark'],
          controlledByOther: false,
        }),
      ),
    ).toBe(true);
    expect(
      proxyReportActive(
        create(BrowserProxyReportSchema, {
          proxyExtensionIds: [],
          controlledByOther: false,
        }),
      ),
    ).toBe(false);
  });
});
