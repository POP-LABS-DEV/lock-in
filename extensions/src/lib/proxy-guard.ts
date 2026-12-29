import { create } from '@bufbuild/protobuf';
import {
  type BrowserProxyReport,
  BrowserProxyReportSchema,
  type ExtensionToHost,
  ExtensionToHostSchema,
} from '../gen/lockin/browser/v1/wire_pb';

const LOCKIN_IDS = new Set(['lockin@lockin.dev']);

type ExtensionInfo = {
  id?: string;
  enabled?: boolean;
  permissions?: string[];
};

type ManagementApi = {
  getAll?: () => Promise<ExtensionInfo[]>;
};

type ProxyApi = {
  settings?: {
    get?: (details: Record<string, never>) => Promise<{ levelOfControl?: string }>;
  };
};

function managementApi(): ManagementApi | undefined {
  return (browser as unknown as { management?: ManagementApi }).management;
}

function proxyApi(): ProxyApi | undefined {
  return (browser as unknown as { proxy?: ProxyApi }).proxy;
}

function isLockin(id: string): boolean {
  if (LOCKIN_IDS.has(id)) return true;
  try {
    return id === browser.runtime.id;
  } catch {
    return false;
  }
}

/** Other enabled add-ons that asked for the proxy permission. */
export async function proxyExtensionIds(): Promise<string[]> {
  const api = managementApi();
  if (typeof api?.getAll !== 'function') return [];
  try {
    const items = await api.getAll();
    return items
      .filter((item) => item.enabled !== false)
      .filter((item) => (item.permissions ?? []).includes('proxy'))
      .map((item) => item.id ?? '')
      .filter((id) => id.length > 0 && !isLockin(id));
  } catch {
    return [];
  }
}

/** True when another add-on currently owns the browser proxy. */
export async function proxyControlledByOther(): Promise<boolean> {
  const api = proxyApi();
  if (typeof api?.settings?.get !== 'function') return false;
  try {
    const current = await api.settings.get({});
    return current.levelOfControl === 'controlled_by_other_extensions';
  } catch {
    return false;
  }
}

export async function readProxyReport(): Promise<BrowserProxyReport> {
  const [ids, controlledByOther] = await Promise.all([
    proxyExtensionIds(),
    proxyControlledByOther(),
  ]);
  return create(BrowserProxyReportSchema, {
    proxyExtensionIds: ids,
    controlledByOther,
  });
}

export async function proxyReportMessage(): Promise<ExtensionToHost> {
  return create(ExtensionToHostSchema, {
    requestId: 'proxy-report',
    kind: { case: 'proxyReport', value: await readProxyReport() },
  });
}

export function proxyReportActive(report: BrowserProxyReport): boolean {
  return report.controlledByOther || report.proxyExtensionIds.length > 0;
}
