import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { describe, expect, it } from 'vitest';

import { PREFLIGHT_BLOCKED, PreflightBlockSchema, SwitchReplySchema, blockOf, warningOf } from '../preflight';

// The two switch goldens the daemon writes (`switch-preflight-blocked.json`, `switch-preflight-warning.json`):
// a change of the daemon's reply that the window cannot read fails here before it fails in a window.
const PROTOCOL = resolve(import.meta.dirname, '../../../../../tests/fixtures/protocol');

function golden(file: string): unknown {
  return JSON.parse(readFileSync(resolve(PROTOCOL, file), 'utf8')) as unknown;
}

describe('the preflight goldens', () => {
  it('reads the 409 of a launch that cannot fit: the code, the sentence and every figure', () => {
    const body = PreflightBlockSchema.parse(golden('switch-preflight-blocked.json'));

    expect(body.error_code).toBe(PREFLIGHT_BLOCKED);
    expect(body.error).toContain('cannot fit');
    expect(body.preflight_facts).toMatchObject({
      model: 'example-gguf',
      weights_mib: 100000,
      available_mib: 30000,
      vram_total_mib: 32000,
      ram_total_mib: 60000,
      engine_holds_mib: 2000,
      estimate_mib: null,
    });
  });

  it('reads the warning of a start that went ahead: the sentence and the figures', () => {
    const reply = SwitchReplySchema.parse(golden('switch-preflight-warning.json'));

    expect(reply.preflight).toContain('may not fit');
    expect(reply.preflight_facts).toMatchObject({ model: 'example-gguf', estimate_mib: 45000, available_mib: 32000, engine_holds_mib: null });
  });

  it('finds the refusal in a failed job and the warning in a succeeded one, and nowhere else', () => {
    const refused = { status: 'failed' as const, error: 'model example-gguf cannot fit', result: golden('switch-preflight-blocked.json') };
    const warned = { status: 'succeeded' as const, result: golden('switch-preflight-warning.json') };

    expect(blockOf(refused)?.facts.weights_mib).toBe(100000);
    expect(blockOf(refused)?.words).toContain('cannot fit');
    expect(blockOf({ ...refused, status: 'succeeded' })).toBeNull();
    expect(warningOf(warned)).toContain('may not fit');
    expect(warningOf({ ...warned, status: 'failed' })).toBeNull();
  });

  it('reads a failed job that carries no structured body as no refusal at all', () => {
    for (const result of [null, undefined, 'a string', { error: 'x' }, { error_code: 'conflict', preflight_facts: { model: 'm' } }, { error_code: PREFLIGHT_BLOCKED }]) {
      expect(blockOf({ status: 'failed', error: 'the GPU is lent', result }), JSON.stringify(result)).toBeNull();
    }
    expect(warningOf({ status: 'succeeded', result: { requested_model: 'm' } })).toBeNull();
    expect(warningOf({ status: 'succeeded', result: { preflight: '  ' } })).toBeNull();
  });

  it('keeps the words of the job when the body has none, and ignores a key it does not know', () => {
    const body = { error_code: PREFLIGHT_BLOCKED, preflight_facts: { model: 'm', weights_mib: 5, brand_new_key: 1 } };

    expect(blockOf({ status: 'failed', error: 'the words of the job', result: body })?.words).toBe('the words of the job');
  });
});
