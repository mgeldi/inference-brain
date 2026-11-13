// The public address an app types, from the gateway read: the one source of the address every screen
// shows and copies (the start page, Settings, the examples, the setup), so no two screens can disagree.
import type { GatewayInfo } from '../api/types';

/**
 * What an app types: `http://127.0.0.1:8081/v1`. A port that listens everywhere answers on loopback too.
 * The port is the one the daemon reports it serves on (`GET /gateway`), never the port a setting asks
 * for next.
 */
export function addressOf(gateway: Pick<GatewayInfo, 'address' | 'port'>): string {
  const wildcard = gateway.address === '' || gateway.address === '0.0.0.0' || gateway.address === '::';
  const host = wildcard ? '127.0.0.1' : gateway.address;
  const bracketed = host.includes(':') && !host.startsWith('[') ? `[${host}]` : host;
  // The URL object spells the scheme, from the one base the dist audit already knows (react-router's).
  const url = new URL('http://localhost');
  url.hostname = bracketed;
  url.port = String(gateway.port);
  url.pathname = '/v1';
  return url.href;
}
