import { describe, expect, it } from 'vitest';

import { chatExample, CONTROL_ROUTES, KEY_PLACEHOLDER, pythonExample, routingOf, statusExample } from '../apiExamples';

// Task UI9: the copyable examples of the API section. What goes in is what the window reads live —
// the address of the public port and the path of the control socket. What never goes in is a key:
// every example names the placeholder, and the fixture token stands in for a real one in the tests.

const ADDRESS = 'http://127.0.0.1:8081/v1';
const SOCKET = '$XDG_RUNTIME_DIR/inference-brain/control.sock';
const TOKEN = 'ib_test_0123456789abcdef0123456789abcdef';

describe('the chat request', () => {
  it('uses PowerShell JSON and environment syntax on Windows', () => {
    const text = chatExample(ADDRESS, "model's-name", true);
    expect(text).toContain('Invoke-RestMethod');
    expect(text).toContain('Bearer $env:IB_KEY');
    expect(text).toContain("model''s-name");
    expect(text).not.toContain('curl ');
    expect(statusExample("C:\\model's\\control.sock", true)).toContain("$env:INFERENCE_BRAIN_SOCKET = 'C:\\model''s\\control.sock'");
  });
  it('is sent to the live address and names the model it asks for', () => {
    const text = chatExample(ADDRESS, 'aster-35b-a3b');

    expect(text).toContain(`${ADDRESS}/chat/completions`);
    expect(text).toContain('aster-35b-a3b');
    expect(text).toContain('Bearer');
    expect(text).toContain('messages');
  });

  it('asks for no model when the window knows none: the port answers for the model that runs', () => {
    const text = chatExample(ADDRESS, null);

    expect(text).toContain(`${ADDRESS}/chat/completions`);
    expect(text).not.toContain('"model"');
  });

  it('writes the placeholder where the key stands, and never a key', () => {
    const text = chatExample(ADDRESS, 'aster-35b-a3b');

    expect(text).toContain(`Bearer ${KEY_PLACEHOLDER}`);
    expect(text).not.toContain(TOKEN);
  });
});

describe('the control call over the socket', () => {
  it('names the live socket and the status route', () => {
    const text = statusExample(SOCKET);

    expect(text).toContain('--unix-socket');
    expect(text).toContain(SOCKET);
    expect(text).toContain('http://localhost/status');
  });

  it('carries no key: the socket is guarded by the filesystem, not by a token', () => {
    const text = statusExample(SOCKET);

    expect(text).not.toContain('Authorization');
    expect(text).not.toContain(KEY_PLACEHOLDER);
    expect(text).not.toContain(TOKEN);
  });
});

describe('the Python client', () => {
  it('points the client at the live address and keeps the key in the environment', () => {
    const text = pythonExample(ADDRESS, 'aster-35b-a3b');

    expect(text).toContain(`base_url="${ADDRESS}"`);
    expect(text).toContain('api_key=os.environ["IB_KEY"]');
    expect(text).toContain('import os');
    expect(text).toContain('chat.completions.create');
    expect(text).toContain('    model="aster-35b-a3b",');
    expect(text).not.toContain(TOKEN);
  });

  it('asks the port for the model it answers for when the window knows none', () => {
    const text = pythonExample(ADDRESS, null);

    expect(text).toContain(`base_url="${ADDRESS}"`);
    expect(text).toContain('    model=client.models.list().data[0].id,');
  });
});

describe('the routes the section lists', () => {
  it('are the routes of docs/control-api.md, by their exact path', () => {
    expect(CONTROL_ROUTES.map((route) => route.name)).toEqual([
      'GET /status',
      'POST /switch',
      'POST /unload',
      'POST /lease',
      'POST /lease/release',
      'GET /energy/history',
      'GET /events',
    ]);
  });

  it('name the body a caller has to send, exactly as the reference spells it', () => {
    const bodies = Object.fromEntries(CONTROL_ROUTES.map((route) => [route.name, route.body]));

    expect(bodies).toEqual({
      'GET /status': null,
      'POST /switch': '{"model": "…", "preset": "…", "port": 8081}',
      'POST /unload': null,
      'POST /lease': '{"holder": "…", "pid": 0, "reason": "…"}',
      'POST /lease/release': '{"lease_id": "…"}',
      'GET /energy/history': 'from_ms, to_ms, step',
      'GET /events': null,
    });
  });

  it('carry no key of any kind', () => {
    const text = CONTROL_ROUTES.map((route) => `${route.name} ${route.body ?? ''}`).join('\n');

    expect(text).not.toContain('Bearer');
    expect(text).not.toContain(TOKEN);
  });
});

describe('the routing word of a catalog', () => {
  it('is the documented default when the catalog states none', () => {
    expect(routingOf({ default_port: 8081 })).toBe('route');
  });

  it('is the word the catalog wrote', () => {
    expect(routingOf({ gateway_routing: 'fixed' })).toBe('fixed');
    expect(routingOf({ gateway_routing: 'loaded' })).toBe('loaded');
  });

  it('falls back to the default on a value that is not a word of the three', () => {
    expect(routingOf({ gateway_routing: 3 })).toBe('route');
    expect(routingOf({ gateway_routing: 'anything' })).toBe('route');
  });
});
