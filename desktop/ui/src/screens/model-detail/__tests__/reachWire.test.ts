import { describe, expect, it } from 'vitest';

import wire from '../../../api/wire/engine-previews.json';
import sample from '../../../api/wire/reach.json';
import { ProfilePreviewSchema, editsPayload, type ProfilePreview } from '../../../api/preview';
import { ROPE_FIELDS, extensionOf, reachOf } from '../reach';
import { previewOf } from './reachFixtures';

// The document the library answers for the memory's reach (`context_reach` of the preview, the
// design's section 9.1), as the window reads it: every member by its exact name, a word it does not
// know read as `unknown`, a document without it read as no reach. The request that takes fields out
// of a row (`unset`) is the object form of `edits`, sent only when something leaves.

const BASE = (wire.engines as Record<string, unknown>).strata as Record<string, unknown>;

/** The library's answer for a Strata row with `reach` as its `context_reach`, parsed as the window parses it. */
function parsed(reach: unknown): ProfilePreview {
  return ProfilePreviewSchema.parse({ ...BASE, context_reach: reach });
}

const OFFERED = {
  trained_tokens: 262_144,
  row: 'none',
  family: { id: 'qwen3.8-flash-next', label: 'Qwen3.8 Flash Next', extends: true },
  extension: {
    method: 'yarn',
    original_context: 262_144,
    max_tokens: 1_048_576,
    stops: [
      { tokens: 524_288, scale: '2' },
      { tokens: 1_048_576, scale: '4' },
    ],
    basis: 'engine',
    scale_stated: true,
    source: 'https://github.com/Niko1221/Strata/blob/main/docs/DETAILS.md',
    companions: [{ field: 'kv_resident', value: '32768' }],
  },
};

describe('the answer of the library', () => {
  it('reads the offered extension, member by member', () => {
    const reach = reachOf(parsed(OFFERED));
    expect(reach).toEqual(OFFERED);
    expect(extensionOf(parsed(OFFERED))).toMatchObject({ method: 'yarn', original: 262_144, max: 1_048_576, basis: 'engine', scaleStated: true, companions: [{ field: 'kv_resident', value: '32768' }] });
  });

  it('reads a managed row (the offer without companions), a custom row (no extension), a model of no entry and a native 1M model', () => {
    expect(extensionOf(parsed({ ...OFFERED, row: 'managed', extension: { ...OFFERED.extension, companions: [] } }))).not.toBeNull();
    expect(extensionOf(parsed({ ...OFFERED, row: 'custom', extension: null }))).toBeNull();
    expect(reachOf(parsed({ ...OFFERED, family: null, extension: null }))?.family).toBeNull();
    const native = parsed({ trained_tokens: 1_048_576, row: 'none', family: { id: 'glm-5.3-flash', label: 'GLM 5.3 Flash', extends: false }, extension: null });
    expect(reachOf(native)?.trained_tokens).toBe(1_048_576);
    expect(extensionOf(native)).toBeNull();
  });

  it('reads a document without a reach as none: the window behaves as it did, and the model file that states no length has no reach', () => {
    expect(parsed(undefined).context_reach).toBeNull();
    expect(parsed(null).context_reach).toBeNull();
    expect(reachOf(parsed({ trained_tokens: 0, row: 'none', family: null, extension: null }))).toBeNull();
  });

  it('reads a word it does not know as `unknown` and then treats the extension as absent', () => {
    expect(parsed({ ...OFFERED, row: 'adopted' }).context_reach?.row).toBe('unknown');
    expect(parsed({ ...OFFERED, extension: { ...OFFERED.extension, basis: 'rumour' } }).context_reach?.extension?.basis).toBe('unknown');
    expect(extensionOf(parsed({ ...OFFERED, extension: { ...OFFERED.extension, basis: 'rumour' } }))).toBeNull();
    expect(extensionOf(parsed({ ...OFFERED, extension: { ...OFFERED.extension, method: 'ntk' } }))).toBeNull();
    // An unknown row word reads as a row of the person's own, and an extension is not offered to it.
    expect(extensionOf(parsed({ ...OFFERED, row: 'adopted' }))).toBeNull();
  });

  it('keeps every engine of the shared wire sample to the contract, when the library has written a reach into it', () => {
    for (const [engine, document] of Object.entries(wire.engines as Record<string, unknown>)) {
      const reach = ProfilePreviewSchema.parse(document).context_reach;
      if (reach === null) continue;
      expect(reach.trained_tokens, engine).toBeGreaterThan(0);
      for (const stop of reach.extension?.stops ?? []) expect(stop.tokens, engine).toBeGreaterThan(reach.trained_tokens);
      const stops = (reach.extension?.stops ?? []).map((stop) => stop.tokens);
      expect(stops, engine).toEqual([...stops].sort((a, b) => a - b));
      expect(reach.extension === null || ['maker', 'engine', 'measured'].includes(reach.extension.basis), engine).toBe(true);
    }
    // The fixture the other tests start from is the library's own preview of a row without any.
    expect(previewOf('strata').context_reach).toBeNull();
  });
});

describe('the shared sample of the library and the window (wire/reach.json)', () => {
  it('reads each of the six answers with the schema, member by member, and keeps what the library wrote', () => {
    for (const key of ['offered', 'managed', 'custom', 'unlisted', 'engine_only', 'native'] as const) {
      expect(parsed(sample[key]).context_reach, key).toEqual(sample[key]);
    }
  });

  it('offers an extension for the first two and for no other, to a custom row and to a model of no entry or a native one', () => {
    expect(extensionOf(parsed(sample.offered))).not.toBeNull();
    expect(extensionOf(parsed(sample.managed))).not.toBeNull();
    for (const key of ['custom', 'unlisted', 'engine_only', 'native'] as const) expect(extensionOf(parsed(sample[key])), key).toBeNull();
    // The model's makers document a longer reach for the Qwen3 file, and this engine has none of it: the family says so.
    expect(reachOf(parsed(sample.engine_only))?.family?.extends).toBe(true);
    expect(reachOf(parsed(sample.native))?.family?.extends).toBe(false);
    expect(reachOf(parsed(sample.offered))?.extension?.scale_stated).toBe(true);
    expect(reachOf(parsed(sample.native))?.trained_tokens).toBe(1_048_576);
  });

  it('is the request the window sends: `set` and `unset` of the object form, the same fields', () => {
    const sent = editsPayload(sample.edits.set, sample.edits.unset);
    expect(Object.keys(sent).sort()).toEqual(['set', 'unset']);
    expect(sent).toEqual(sample.edits);
    // The window takes the three rope fields out of a managed row in its own order; the set is what the sample says.
    const ropeFields = [...ROPE_FIELDS].sort();
    expect([...sample.edits.unset].sort()).toEqual(ropeFields);
  });
});

describe('the request that takes fields out of a row', () => {
  const edits = [{ field: 'context_per_slot', value: '262144' }];

  it('is the plain list while nothing leaves', () => {
    expect(editsPayload(edits)).toEqual(edits);
    expect(editsPayload(edits, [])).toEqual(edits);
  });

  it('is the object form, `set` and `unset`, when the rope fields of an extension leave', () => {
    expect(editsPayload(edits, ['rope.scale', 'rope.original_context', 'rope.scaling'])).toEqual({
      set: edits,
      unset: ['rope.scale', 'rope.original_context', 'rope.scaling'],
    });
    expect(editsPayload([], ['rope.scale'])).toEqual({ set: [], unset: ['rope.scale'] });
  });
});
