import { create } from '@bufbuild/protobuf';
import {
  type ExtensionToHost,
  ExtensionToHostSchema,
  NetworkControlRequestSchema,
} from '../gen/lockin/browser/v1/wire_pb';

const OPEN_ROUTES = new Set(['/network', '/network/blocked', '/settings/device']);

export function networkControlMessage(
  action: string,
  upstreamId = '',
  route = '',
): ExtensionToHost {
  return create(ExtensionToHostSchema, {
    requestId: `network-${action}`,
    kind: {
      case: 'networkControl',
      value: create(NetworkControlRequestSchema, {
        action,
        upstreamId,
        route,
      }),
    },
  });
}

export function allowedOpenRoute(route: string): string {
  return OPEN_ROUTES.has(route) ? route : '/network';
}
