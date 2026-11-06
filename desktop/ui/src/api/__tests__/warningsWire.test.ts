import { describe, expect, it } from 'vitest';

import { loadScenario } from '../fixtureData';
import { expertPreview, savedArgsOf, withExpertCatalog } from '../fixtureExpert';
import { modelPreview } from '../fixtureModelDetail';
import { ProfilePreviewSchema, type KnobEdit, type PlanWarning } from '../preview';
import warningsWire from '../wire/warnings.json';

// T-093: the profile preview judges a launch against the model file and answers `PlanWarning`s.
// `wire/warnings.json` is what the library writes for two real previews (src/desktop/
// warning_wire_tests.rs compares it with the library and regenerates it). These tests read it with
// the schema the Tauri API uses, and hold the fixture's invented warnings to the same words: the
// fixture cannot read a model file, but it must not paraphrase the rule.

interface Case {
  readonly id: string;
  readonly model: string;
  readonly edits: readonly KnobEdit[];
  readonly warnings: readonly PlanWarning[];
}

const WarningsSchema = ProfilePreviewSchema.shape.warnings;

function cases(): readonly Case[] {
  return warningsWire.cases;
}

function found(id: string): Case {
  const wanted = cases().find((candidate) => candidate.id === id);
  if (wanted === undefined) throw new Error(`no case ${id}`);
  return wanted;
}

/** The fixture daemon's warnings for a model of the `ready` scenario with `edits` staged. */
async function fixtureWarnings(modelKey: string, edits: readonly KnobEdit[]): Promise<readonly PlanWarning[]> {
  const ready = await loadScenario('ready');
  if (ready.preview === null || ready.dashboard === null) throw new Error('the ready scenario has no preview');
  const product = withExpertCatalog(ready.product, ready.preview, { full: false, sliceOn: true });
  const dashboard = ready.dashboard;
  const base = modelPreview(ready.preview, { modelKey, edits, product, dashboard, search: '' });
  return expertPreview(base, { modelKey, edits, args: savedArgsOf(product, modelKey), product, dashboard }).warnings;
}

describe('what the library writes for the warnings of the preview', () => {
  it('reads back as written, with the rule, what breaks it and why it holds', () => {
    expect(cases().length).toBeGreaterThanOrEqual(3);
    for (const written of cases()) {
      expect(WarningsSchema.parse(written.warnings), written.id).toEqual(written.warnings);
    }
    const [head] = found('r02_cache_block_over_a_narrow_head').warnings;
    expect(head).toMatchObject({ rule: 'R-02' });
    expect(head?.detail).not.toBe('');
    expect(head?.why).not.toBe('');
    expect(found('no_edit_no_warning').warnings).toEqual([]);
  });

  it('holds the fixture to the words of R-02 for a cache type that does not divide the head', async () => {
    const written = found('r02_cache_block_over_a_narrow_head');
    // The fixture's `gale-code-24b` has a head of 80 values, as the library's file does.
    expect(await fixtureWarnings('gale-code-24b', written.edits)).toEqual(written.warnings);
  });

  it('holds the fixture to the words of R-10 for MTP asked of a file with no MTP head', async () => {
    const written = found('r10_mtp_from_a_file_with_no_head');
    // `dune-scout-17b` has a head of 128 values (a whole number of blocks) and no MTP head.
    expect(await fixtureWarnings('dune-scout-17b', written.edits)).toEqual(written.warnings);
  });

  it('has no warning in the fixture where the library has none', async () => {
    expect(await fixtureWarnings('dune-scout-17b', found('no_edit_no_warning').edits)).toEqual(found('no_edit_no_warning').warnings);
  });
});
