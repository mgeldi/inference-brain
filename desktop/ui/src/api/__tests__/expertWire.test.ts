import { describe, expect, it } from 'vitest';

import { loadScenario } from '../fixtureData';
import { expertPreview, factsOf, withExpertCatalog } from '../fixtureExpert';
import { modelPreview } from '../fixtureModelDetail';
import { ProfileFactsSchema, closesChoice, lockOf } from '../expert';
import { ProfilePreviewSchema, type KnobEdit } from '../preview';
import expertWire from '../wire/expert.json';

// T-09U: the Expert view reads two documents of the library: the facts behind the options of a model
// (`profile_facts`) and the preview over raw arguments that are being typed (`profile_preview` with
// `args`). `wire/expert.json` is what the library writes for a real catalog of three rows on two
// builds, and for a row on a build whose program is gone (src/desktop/expert_wire_tests.rs compares it with the library and regenerates it). These
// tests read it with the schemas the Tauri API uses and hold the fixture's answers to the same
// shapes and the same words: the fixture reads no file and no build, but it must not paraphrase a
// lock or invent a field.

const FactsSchema = ProfileFactsSchema;
const UntypedSchema = ProfilePreviewSchema.shape.untyped_args;

describe('what the library writes for the facts of a model', () => {
  const alpha = FactsSchema.parse(expertWire.facts.alpha);
  const small = FactsSchema.parse(expertWire.facts.small);

  it('reads the file: the layers, the MTP head, the thinking of the template and the projector', () => {
    expect(alpha).toMatchObject({ layers: 48, mtpHead: true, thinks: true, projector: { file: 'mmproj.gguf', sizeMib: 2 } });
    // `small` has a projector of no row and a file with no MTP tensors: nothing is claimed of either.
    // Its template was read and speaks of no thinking, which is an answer and not a gap.
    expect(small.projector).toBeNull();
    expect(small.mtpHead).toBe(false);
    expect(small.thinks).toBe(false);
  });

  it('locks the cache types the active build lacks and names the build that has them', () => {
    const turbo = alpha.kvTypes.find((type) => type.value === 'turbo3');
    expect(turbo?.lock).toEqual({ code: 'needs_build', build: 'turbo' });
    expect(alpha.kvTypes.find((type) => type.value === 'q8_0')?.lock).toBeNull();
    expect(alpha.kvTypes.length).toBeGreaterThan(8);
    // The V side states the same set, and the page reads one list.
    expect(lockOf(alpha, 'kv.v', 'turbo3')).toEqual(turbo?.lock);
    expect(new Set(alpha.kvTypes.map((type) => type.value)).size).toBe(alpha.kvTypes.length);
  });

  it('lists the speculative methods and leaves the draft model to its own word', () => {
    for (const mode of ['off', 'mtp', 'draft', 'ngram']) expect(lockOf(alpha, 'speculative.mode', mode), mode).toBeNull();
    // A smaller model is there and its tokenizer is not compared: "cannot tell", not "available".
    expect(alpha.draftModel).toEqual({ code: 'unknown' });
    // The smallest model of the catalog has nothing that could draft for it.
    expect(small.draftModel).toEqual({ code: 'no_draft_model' });
  });

  it('says "cannot tell" for a choice that needs a build whose files cannot be read, and leaves it choosable', () => {
    const lost = FactsSchema.parse(expertWire.facts.lost);
    // The program of the build is gone: the library cannot say it has the TurboQuant types, so it does not
    // say they are available either. A type that needs no feature of the build is open.
    expect(lockOf(lost, 'kv.k', 'turbo3')).toEqual({ code: 'unknown' });
    expect(lockOf(lost, 'kv.v', 'turbo3')).toEqual({ code: 'unknown' });
    expect(lockOf(lost, 'kv.k', 'q8_0')).toBeNull();
    // The page keeps "cannot tell" selectable; a verdict closes its choice.
    expect(closesChoice(lockOf(lost, 'kv.k', 'turbo3'))).toBe(false);
    expect(closesChoice(lockOf(alpha, 'kv.k', 'turbo3'))).toBe(true);
    // A file that states no template is unknown of the thinking, never "does not think".
    expect(lost.thinks).toBeNull();
  });

  it('names the sampling sets of the family with the values each states', () => {
    const coding = alpha.samplingSets.find((set) => set.id === 'qwen-coding');
    expect(coding?.values.find((value) => value.name === 'temperature')).toEqual({ name: 'temperature', value: '0.6' });
    expect(small.samplingSets).toEqual([]);
  });

  it('holds the fixture to the same shape of lock', () => {
    const fixture = factsOf('aster-35b-a3b', 'llama-cpp');
    const fixtureLock = fixture.kvTypes.find((type) => type.value === 'turbo3')?.lock;
    expect(Object.keys(fixtureLock ?? {}).sort()).toEqual(Object.keys(alpha.kvTypes.find((type) => type.value === 'turbo3')?.lock ?? {}).sort());
    // The fixture's options re-read through the schema come back as they went in.
    const wire = {
      layers: fixture.layers,
      options: fixture.options,
      draft_model: fixture.draftModel,
      mtp_head: fixture.mtpHead,
      thinks: fixture.thinks,
      sampling_sets: fixture.samplingSets,
      projector: fixture.projector === null ? null : { file: fixture.projector.file, size_mib: fixture.projector.sizeMib },
    };
    expect(FactsSchema.parse(wire)).toEqual(fixture);
  });
});

describe('what the library writes for the preview over raw arguments being typed', () => {
  const { preview } = expertWire;

  it('lists the raw arguments no typed field holds, each with its values as written', () => {
    expect(preview.saved_untyped_args).toEqual([]);
    expect(UntypedSchema.parse(preview.untyped_args)).toEqual(['--jinja', '--chat-template-file qwen.jinja']);
  });

  it('lifts a typed edit out of the arguments that were typed', () => {
    expect(preview.lift_required.from).toEqual(preview.typed_args);
    expect(preview.lift_required.lifted).toEqual(['-ctk q8_0']);
    expect(preview.warnings.map((warning) => warning.rule)).toEqual(['R-02']);
  });

  it('is what the fixture answers for the same arguments and edit', async () => {
    const ready = await loadScenario('ready');
    if (ready.preview === null || ready.dashboard === null) throw new Error('the ready scenario has no preview');
    const product = withExpertCatalog(ready.product, ready.preview, { full: false, sliceOn: true });
    const edits: KnobEdit[] = preview.edits;
    const base = modelPreview(ready.preview, { modelKey: 'aster-35b-a3b', edits, product, dashboard: ready.dashboard, search: '' });

    const answer = expertPreview(base, { modelKey: 'aster-35b-a3b', edits, args: preview.typed_args, product, dashboard: ready.dashboard });

    expect(answer.untyped_args).toEqual(preview.untyped_args);
    expect(answer.lift_required?.lifted).toEqual(preview.lift_required.lifted);
    expect(answer.lift_required?.to).toEqual(preview.lift_required.to);
    expect(answer.lift_required?.from).toEqual(preview.lift_required.from);
  });
});
