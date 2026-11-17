import { describe, expect, it } from 'vitest';

import { KNOB } from '../knobs';
import { ROPE_FIELDS, contextChange } from '../reach';
import { argsAfterLift, fieldsFor } from '../apply';
import { previewOf, reachOffered, ropeOf, stating, withReach } from './reachFixtures';

// What apply writes for the memory and its extension (`fieldsFor`): the three rope fields and the
// cache window into the row's typed profile, numbers where the catalog has numbers, the fields that
// leave taken out again, and the raw arguments of a hand-written row gone with the lift.

const K = 1024;
const row = { slot_policy: 'shared_pool', effective_slots: 1 } as const;
const WINDOW = [{ field: KNOB.residentWindow, value: '32768' }] as const;

function fields(value: unknown): Record<string, unknown> {
  if (typeof value !== 'object' || value === null || Array.isArray(value)) throw new Error('not an object');
  return value as Record<string, unknown>;
}

describe('an extension written to the row', () => {
  const saved = withReach(previewOf('strata'), reachOffered('engine', 'none', WINDOW));

  it('puts the rope table and the cache window in the profile, the memory in the row, with numbers where the catalog has numbers', () => {
    const edits = contextChange(saved, 512 * K).edits;
    const written = fields(fieldsFor({ row, catalog: { fields: { profile: { max_output_tokens: 131_072 } }, context: 262_144 }, edits, lift: null }));
    expect(written.context).toBe(524_288);
    expect(written.profile).toEqual({
      max_output_tokens: 131_072,
      rope: { scaling: 'yarn', scale: '2', original_context: 262_144 },
      kv_resident: 32_768,
    });
  });

  it('writes the memory into the profile of a row that states it there, with the same rope table', () => {
    const edits = contextChange(saved, 1024 * K).edits;
    const written = fields(fieldsFor({ row, catalog: { fields: { profile: { context_per_slot: 262_144 } }, context: 0 }, edits, lift: null }));
    expect(fields(written.profile).context_per_slot).toBe(1_048_576);
    expect(fields(written.profile).rope).toEqual({ scaling: 'yarn', scale: '4', original_context: 262_144 });
  });
});

describe('an extension taken back', () => {
  const managed = stating(withReach(previewOf('strata'), reachOffered('engine', 'managed'), 512 * K, 1024 * K), ropeOf('2'));
  const rope = { scaling: 'yarn', scale: '2', original_context: 262_144 };

  it('takes the three rope fields out of the profile, and the empty table with them, and keeps the rest', () => {
    const change = contextChange(managed, 256 * K);
    expect(change.unset).toEqual([...ROPE_FIELDS]);
    const written = fields(
      fieldsFor({ row, catalog: { fields: { profile: { rope, kv_resident: 32_768 } }, context: 524_288 }, edits: change.edits, lift: null, unset: change.unset }),
    );
    expect(written.context).toBe(262_144);
    expect(written.profile).toEqual({ kv_resident: 32_768 });
    // A row that had nothing else is left with an empty profile, not with an empty `rope` table.
    const bare = fields(fieldsFor({ row, catalog: { fields: { profile: { rope } }, context: 524_288 }, edits: change.edits, lift: null, unset: change.unset }));
    expect(bare.profile).toEqual({});
  });

  it('drops the raw rope words a hand-written row had, through the lift the preview reports', () => {
    const args = ['--jinja', '--rope-scaling', 'yarn', '--rope-scale', '4', '--yarn-orig-ctx', '262144'];
    const lift = { from: args, to: ['--jinja'], lifted: ['--rope-scaling yarn', '--rope-scale 4', '--yarn-orig-ctx 262144'] };
    expect(argsAfterLift(args, lift.lifted)).toEqual(['--jinja']);
    const change = contextChange(managed, 256 * K);
    const written = fields(fieldsFor({ row, catalog: { fields: { args }, context: 1_048_576 }, edits: change.edits, lift, unset: change.unset }));
    expect(written.args).toEqual(['--jinja']);
    expect(written.context).toBe(262_144);
    // The row had no typed rope table: nothing to take out of the profile, so none is written.
    expect(written.profile).toBeUndefined();
  });

  it('writes nothing of the rope for a memory that stays within the trained length of a row that has none', () => {
    const none = withReach(previewOf('strata'), reachOffered('engine', 'none', WINDOW));
    const change = contextChange(none, 128 * K);
    const written = fields(fieldsFor({ row, catalog: { fields: {}, context: 262_144 }, edits: change.edits, lift: null, unset: change.unset }));
    expect(written).toEqual({ context: 131_072 });
  });
});
