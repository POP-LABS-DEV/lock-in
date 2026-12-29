import { describe, expect, it } from 'vitest';
import { allowedOpenRoute, networkControlMessage } from './network-control';

describe('network control', () => {
  it('builds a start request the host can read', () => {
    const message = networkControlMessage('start');
    expect(message.requestId).toBe('network-start');
    expect(message.kind.case).toBe('networkControl');
    if (message.kind.case !== 'networkControl') return;
    expect(message.kind.value.action).toBe('start');
  });

  it('keeps protected opens on a known Lock-In route', () => {
    expect(allowedOpenRoute('/network/blocked')).toBe('/network/blocked');
    expect(allowedOpenRoute('/settings/device')).toBe('/settings/device');
    expect(allowedOpenRoute('/unknown')).toBe('/network');
  });
});
