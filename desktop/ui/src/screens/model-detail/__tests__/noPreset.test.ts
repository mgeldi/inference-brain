// WIN-226: once a preset was chosen there was no way back to "No preset: the engine's own values".
// "No preset" takes the preset's fields out of the row's typed profile and nothing else, and is
// offered only where that brings the engine's values back.
import { describe, expect, it } from 'vitest';

import type { KnobState, ProfilePreview } from '../../../api/preview';
import { fieldsFor } from '../apply';
import { presetsClearable } from '../choices';
import { PRESET_FIELDS } from '../expert/profile';
import { KNOB } from '../knobs';
import { NOTHING_STAGED, changeKinds, isStaged } from '../staging';

const row = { slot_policy: null, effective_slots: null } as const;

describe('"No preset" in the saved fields', () => {
  it('takes the preset fields out of the profile and keeps the rest', () => {
    const catalog = {
      fields: { profile: { kv: { k: 'q8_0', v: 'q8_0' }, speculative: { mode: 'none' }, reasoning: { mode: 'on' } } },
      context: 32_768,
    };
    const fields = fieldsFor({ row, catalog, edits: [], lift: null, unset: PRESET_FIELDS });
    expect(fields).toEqual({ profile: { reasoning: { mode: 'on' } } });
  });

  it('writes nothing for a profile that states none of them', () => {
    const catalog = { fields: { profile: { reasoning: { mode: 'on' } } }, context: 32_768 };
    expect(fieldsFor({ row, catalog, edits: [], lift: null, unset: PRESET_FIELDS })).toEqual({});
  });

  it('is a staged change of the preset', () => {
    const staged = { ...NOTHING_STAGED, clearPreset: true };
    expect(isStaged(staged)).toBe(true);
    expect(changeKinds([], staged)).toEqual(['preset']);
  });
});

function knob(name: string, value: string | null, source: KnobState['source']): KnobState {
  return { name, knob: name.split('.')[0] ?? name, fields: [name], value, source, takes: '', gate: { state: 'editable' } };
}

function preview(knobs: readonly KnobState[]): ProfilePreview {
  return { knobs } as unknown as ProfilePreview;
}

describe('where "No preset" is offered', () => {
  it('is offered for preset fields the typed profile states', () => {
    expect(presetsClearable(preview([knob(KNOB.kvK, 'q8_0', 'row'), knob(KNOB.kvV, 'q8_0', 'row')]), false)).toBe(true);
  });

  it('is not offered where nothing is set or a raw argument holds a field', () => {
    expect(presetsClearable(preview([knob(KNOB.kvK, null, null)]), false)).toBe(false);
    expect(presetsClearable(preview([knob(KNOB.kvK, 'q8_0', 'row'), knob(KNOB.kvV, 'q8_0', 'raw')]), false)).toBe(false);
  });
});
