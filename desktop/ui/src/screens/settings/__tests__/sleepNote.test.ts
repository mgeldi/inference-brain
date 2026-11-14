// With "Sleep when idle" on, the row says what the running model does: a plain unload when
// its launch cannot keep its conversation, kept loaded by the policy, or held off for the daemon's
// reason. A model that sleeps with its conversation, or a switch that is off, says nothing.
import { describe, expect, it } from 'vitest';

import type { ModelRow, Status } from '../../../api';
import { createI18n } from '../../../i18n';
import { noteModelOf, sleepNote } from '../sleepNote';

type Hibernation = Status['hibernation'];

function hibernation(edit: Partial<Hibernation> = {}, unsupported = 'unload'): Hibernation {
  return {
    policy: { enabled: true, idle_minutes: 5, max_contexts: 4, max_cache_bytes: 1024, unsupported_backend: unsupported },
    state: 'loaded',
    remembered_model: 'qwen-plain',
    public_port: 8081,
    restore_mode: 'cold_reload',
    queued_requests: 0,
    running_requests: 0,
    admitted_requests: 0,
    idle_ms: 0,
    cache_usage: null,
    blocked_reason: null,
    conversation_kept: false,
    ...edit,
  };
}

describe('the note of the running model under "Sleep when idle"', () => {
  it('says a launch that cannot keep its conversation sleeps by unloading', () => {
    expect(sleepNote(hibernation())).toEqual({ kind: 'cold', model: 'qwen-plain' });
  });

  it('says the policy keeps it loaded when it is set so', () => {
    expect(sleepNote(hibernation({}, 'keep_loaded'))).toEqual({ kind: 'kept', model: 'qwen-plain' });
  });

  it('names the daemon’s reason when sleeping is held off', () => {
    const note = sleepNote(hibernation({ blocked_reason: 'GPU lease is active' }));
    expect(note).toEqual({ kind: 'blocked', model: 'qwen-plain', reason: 'GPU lease is active' });
  });

  it('says nothing for a model that keeps its conversation, a switch that is off, or no loaded model', () => {
    expect(sleepNote(hibernation({ restore_mode: 'native_cache' }))).toBeNull();
    expect(sleepNote(hibernation({ state: 'sleeping' }))).toBeNull();
    expect(sleepNote(hibernation({ remembered_model: null }))).toBeNull();
    const off = hibernation();
    expect(sleepNote({ ...off, policy: off.policy === null ? null : { ...off.policy, enabled: false } })).toBeNull();
  });

  it('has words in both languages', () => {
    for (const i18n of [createI18n('en'), createI18n('de')]) {
      for (const key of ['settings.sleep.idleCold', 'settings.sleep.idleKept', 'settings.sleep.idleBlocked'] as const) {
        expect(i18n.t(key, { model: 'qwen-plain', reason: 'x' })).toContain('qwen-plain');
      }
    }
  });
});

describe('the model a sleep note names', () => {
  it('is the catalog name, and says whether the launch runs one slot', () => {
    const row = { key: 'gpt-oss-20b', display_name: 'gpt-oss 20B', effective_slots: 1, parallel_slots: 1 } as unknown as ModelRow;
    expect(noteModelOf('gpt-oss-20b', [row])).toEqual({ name: 'gpt-oss 20B', oneSlot: true });
    expect(noteModelOf('gpt-oss-20b', [{ ...row, effective_slots: 4, parallel_slots: 4 }])).toEqual({ name: 'gpt-oss 20B', oneSlot: false });
    expect(noteModelOf('gone', [row])).toEqual({ name: 'gone', oneSlot: false });
    // A launch of one slot that sleeps cold is not told to start with one slot.
    const de = createI18n('de');
    expect(de.t('settings.sleep.idleColdOneSlot', { model: 'gpt-oss 20B' })).not.toContain('-np 1');
    expect(de.t('settings.sleep.idleCold', { model: 'gpt-oss 20B' })).toContain('-np 1');
  });
});
