import { describe, expect, it } from 'vitest';

import type { ContextReach, ProfilePreview } from '../../../api/preview';
import { KNOB } from '../knobs';
import { ROPE_FIELDS, ceilingWith, contextChange, extensionOf, inZone, reachOf, rowWordOf, stopFor, withoutExtension } from '../reach';
import { NOTHING_STAGED, changeKinds, editsOf, unsetOf } from '../staging';
import { offered, previewOf, reachOffered, ropeOf, stating, withReach } from './reachFixtures';

// What the Memory slider writes past the length a model was trained for: the table of the design
// (4.2), cell by cell. The library says what is offered; the window turns it into typed edits.

const WINDOW = [{ field: KNOB.residentWindow, value: '32768' }] as const;
const K = 1024;

function strata(reach: ContextReach | null, memory = 256 * K, ceiling = memory): ProfilePreview {
  return withReach(previewOf('strata'), reach, memory, ceiling);
}

describe('the edits of a memory (table 4.2)', () => {
  it('a row with no rope words, at most the trained length: the memory alone, nothing to take out', () => {
    const preview = strata(reachOffered('engine', 'none', WINDOW));
    expect(contextChange(preview, 128 * K)).toEqual({ edits: [{ field: KNOB.context, value: '131072' }], unset: [] });
    expect(contextChange(preview, 256 * K)).toEqual({ edits: [{ field: KNOB.context, value: '262144' }], unset: [] });
  });

  it('a row with rope words that are the slider’s own, at most the trained length: the memory, and the three fields it states leave', () => {
    const preview = stating(strata(reachOffered('engine', 'managed'), 512 * K, 1024 * K), ropeOf('2'));
    expect(contextChange(preview, 256 * K)).toEqual({ edits: [{ field: KNOB.context, value: '262144' }], unset: [...ROPE_FIELDS] });
    // Only the fields it states: a managed row with no original context takes two out.
    const lean = stating(strata(reachOffered('engine', 'managed'), 512 * K, 1024 * K), { 'rope.scaling': 'yarn', 'rope.scale': '2' });
    expect(contextChange(lean, 128 * K).unset).toEqual(['rope.scaling', 'rope.scale']);
  });

  it('above the trained length with an extension offered: the memory, the three rope fields at the factor of the stop, and the companions', () => {
    const preview = strata(reachOffered('engine', 'none', WINDOW));
    expect(contextChange(preview, 512 * K)).toEqual({
      edits: [
        { field: KNOB.context, value: '524288' },
        { field: 'rope.scaling', value: 'yarn' },
        { field: 'rope.scale', value: '2' },
        { field: 'rope.original_context', value: '262144' },
        { field: KNOB.residentWindow, value: '32768' },
      ],
      unset: [],
    });
    const million = contextChange(preview, 1024 * K).edits;
    expect(million.find((edit) => edit.field === 'rope.scale')?.value).toBe('4');
  });

  it('takes the factor of the smallest stop that covers an exact size, not the exact ratio', () => {
    const preview = strata(reachOffered('engine'));
    const scale = (tokens: number): string | undefined => contextChange(preview, tokens).edits.find((edit) => edit.field === 'rope.scale')?.value;
    expect(scale(263_000)).toBe('2');
    expect(scale(400_000)).toBe('2');
    expect(scale(524_288)).toBe('2');
    expect(scale(524_289)).toBe('4');
    expect(scale(900_000)).toBe('4');
  });

  it('writes a companion only when the offer lists one: a model with the window stated has none', () => {
    const none = contextChange(strata(reachOffered('engine', 'none', [])), 512 * K).edits;
    expect(none.map((edit) => edit.field)).toEqual([KNOB.context, 'rope.scaling', 'rope.scale', 'rope.original_context']);
  });

  it('a row whose rope words are the person’s own (custom) gets the memory alone, and its words are never touched', () => {
    const preview = stating(strata(reachOffered('engine', 'custom'), 256 * K, 256 * K), { 'rope.scaling': 'linear', 'rope.scale': '3' });
    expect(contextChange(preview, 128 * K)).toEqual({ edits: [{ field: KNOB.context, value: '131072' }], unset: [] });
    expect(contextChange(preview, 512 * K)).toEqual({ edits: [{ field: KNOB.context, value: '524288' }], unset: [] });
  });

  it('a word nobody knows for the row reads as custom and touches nothing', () => {
    const unknown = { ...reachOffered('engine'), row: 'unknown' } as ContextReach;
    const preview = stating(strata(unknown), ropeOf('2'));
    expect(rowWordOf(unknown)).toBe('custom');
    expect(contextChange(preview, 128 * K)).toEqual({ edits: [{ field: KNOB.context, value: '131072' }], unset: [] });
    expect(contextChange(preview, 512 * K).edits).toHaveLength(1);
  });

  it('a model with no reach, none offered, or a model of no entry gets the memory alone', () => {
    expect(contextChange(strata(null), 512 * K)).toEqual({ edits: [{ field: KNOB.context, value: '524288' }], unset: [] });
    const unlisted: ContextReach = { trained_tokens: 262_144, row: 'none', family: null, extension: null };
    expect(contextChange(strata(unlisted), 512 * K).edits).toHaveLength(1);
    expect(contextChange(null, 100).edits).toEqual([{ field: KNOB.context, value: '100' }]);
  });
});

describe('what the page takes of the offer', () => {
  it('reads the reach only for a file that states a length', () => {
    expect(reachOf(strata(null))).toBeNull();
    expect(reachOf(strata({ ...reachOffered(), trained_tokens: 0 }))).toBeNull();
    expect(reachOf(strata(reachOffered()))?.trained_tokens).toBe(262_144);
  });

  it('takes the stops of the library, ascending, and adds none of its own', () => {
    const shuffled: ContextReach = { ...reachOffered(), extension: { ...offered('engine'), stops: [...offered('engine').stops].reverse() } };
    expect(extensionOf(strata(shuffled))?.stops.map((stop) => stop.tokens)).toEqual([524_288, 1_048_576]);
    // A stop at or below the trained length is not an extension.
    const low: ContextReach = { ...reachOffered(), extension: { ...offered('engine'), stops: [{ tokens: 262_144, scale: '1' }] } };
    expect(extensionOf(strata(low))).toBeNull();
  });

  it('treats a method or a basis it does not know as no extension (it cannot say who vouches for it)', () => {
    const method = { ...reachOffered(), extension: { ...offered('engine'), method: 'unknown' } } as ContextReach;
    const basis = { ...reachOffered(), extension: { ...offered('engine'), basis: 'unknown' } } as ContextReach;
    expect(extensionOf(strata(method))).toBeNull();
    expect(extensionOf(strata(basis))).toBeNull();
  });

  it('offers nothing to a custom row, nor on an engine that does not take the three rope fields as typed edits', () => {
    expect(extensionOf(strata(reachOffered('engine', 'custom')))).toBeNull();
    const locked = strata(reachOffered());
    const knobs = locked.knobs.map((knob) => (knob.name === 'rope.scale' ? { ...knob, gate: { state: 'locked' as const, reason: 'no', link: '' } } : knob));
    expect(extensionOf({ ...locked, knobs })).toBeNull();
    // PolyStrata declares none of the three.
    const poly = withReach(previewOf('llama-cpp'), reachOffered('maker'));
    const missing = { ...poly, knobs: poly.knobs.filter((knob) => !knob.name.startsWith('rope.')) };
    expect(extensionOf(missing)).toBeNull();
  });

  it('knows the extended zone: above the length the model was trained for, and only there', () => {
    const reach = reachOffered();
    expect([128 * K, 256 * K, 256 * K + 1, 512 * K, 1024 * K].map((tokens) => inZone(reach, tokens))).toEqual([false, false, true, true, true]);
    expect(inZone(null, 1024 * K)).toBe(false);
  });

  it('finds the stop that covers a size, and the last one for a size past the end', () => {
    const extension = extensionOf(strata(reachOffered()));
    if (extension === null) throw new Error('no extension');
    expect(stopFor(extension, 300 * K)?.scale).toBe('2');
    expect(stopFor(extension, 2000 * K)?.scale).toBe('4');
  });

  it('puts the slider’s ceiling at the larger of the row and the end of the extension', () => {
    const preview = strata(reachOffered());
    expect(ceilingWith(preview, extensionOf(preview))).toBe(1_048_576);
    expect(ceilingWith(preview, null)).toBe(262_144);
    expect(ceilingWith(null, null)).toBeNull();
  });

  it('is withdrawn for the setup wizard, which offers the trained length and no more', () => {
    const preview = strata(reachOffered());
    const wizard = withoutExtension(preview);
    expect(extensionOf(wizard)).toBeNull();
    expect(reachOf(wizard)?.trained_tokens).toBe(262_144);
    expect(contextChange(wizard, 512 * K).edits).toHaveLength(1);
    expect(withoutExtension(null)).toBeNull();
  });
});

describe('the staged edits of a memory', () => {
  const preview = strata(reachOffered('engine', 'none', WINDOW));
  const at = (tokens: number | null) => ({ ...NOTHING_STAGED, context: tokens });

  it('stage the memory with its extension, and a memory put back where the row has it stages nothing', () => {
    expect(editsOf(at(512 * K), preview, null).map((edit) => edit.field)).toEqual([KNOB.context, 'rope.scaling', 'rope.scale', 'rope.original_context', KNOB.residentWindow]);
    expect(editsOf(at(256 * K), preview, null)).toEqual([]);
    expect(unsetOf(at(256 * K), preview)).toEqual([]);
  });

  it('a managed row moved back below the trained length takes its rope fields out, unless the Expert view stages one itself', () => {
    const managed = stating(strata(reachOffered('engine', 'managed'), 512 * K, 1024 * K), ropeOf('2'));
    expect(unsetOf(at(256 * K), managed)).toEqual([...ROPE_FIELDS]);
    expect(unsetOf(at(512 * K), managed)).toEqual([]);
    const expert = { ...at(256 * K), expert: { 'rope.scale': '3' } };
    expect(unsetOf(expert, managed)).toEqual(['rope.scaling', 'rope.original_context']);
  });

  it('a managed row moved from 1M to 512K changes the factor and takes nothing out', () => {
    const managed = stating(strata(reachOffered('engine', 'managed'), 1024 * K, 1024 * K), ropeOf('4'));
    const edits = editsOf(at(512 * K), managed, null);
    expect(edits.find((edit) => edit.field === 'rope.scale')?.value).toBe('2');
    expect(unsetOf(at(512 * K), managed)).toEqual([]);
  });

  it('count the rope fields and the cache window as the memory’s change, not the preset’s', () => {
    const edits = editsOf(at(512 * K), preview, null);
    expect(changeKinds(edits)).toEqual(['context']);
  });
});
