import { describe, expect, it } from 'vitest';

import type { ModelRow } from '../../../api';
import type { ProfileFacts } from '../../../api/expert';
import { FIXTURE_RECIPES, fixtureFit } from '../../../api/fixtureRecipes';
import { ProfilePreviewSchema, type ProfilePreview } from '../../../api/preview';
import type { Recipe } from '../../../api/recipes';
import { createI18n } from '../../../i18n';
import { isRecipeOf, orderedRecipes, recipesOfRow, rowOfRecipe } from '../match';
import { changeCount, isStaged, needOf, plansOf, stagedBy, valuesOf, type Plan } from '../values';
import { adjustedWords, kindWords, loweringWords, needsWords, provenanceText, settingName, sizeWords, summaryOf, valueWords, wasAdjusted } from '../words';

const en = createI18n('en');
const de = createI18n('de');

function recipe(id: string): Recipe {
  const found = FIXTURE_RECIPES.find((candidate) => candidate.id === id);
  if (found === undefined) throw new Error(`the fixture has no recipe ${id}`);
  return found;
}

function row(change: Partial<ModelRow>): ModelRow {
  const base = { key: 'x', display_name: 'X', file: 'x/x.gguf', model_ref: null, local_path: null, available: true, availability: 'available' };
  return { ...base, ...change } as unknown as ModelRow;
}

interface Knob {
  readonly name: string;
  readonly value: string | null;
  readonly gate?: 'locked' | 'raw';
}

/** A preview with the knobs named, each editable unless it says otherwise. */
function preview(knobs: readonly Knob[]): ProfilePreview {
  return ProfilePreviewSchema.parse({
    model: 'm',
    engine: 'llama-cpp',
    verdict: { state: 'fits', free_mib: 1024 },
    knobs: knobs.map((knob) => ({
      name: knob.name,
      knob: knob.name.split('.')[0],
      fields: [knob.name],
      value: knob.value,
      source: knob.value === null ? null : 'row',
      takes: 'text',
      gate:
        knob.gate === 'locked'
          ? { state: 'locked', reason: 'only the engine can', link: '' }
          : knob.gate === 'raw'
            ? { state: 'set_by_raw', arg: '-ctk' }
            : { state: 'editable' },
    })),
  });
}

const LLAMA_KNOBS: readonly Knob[] = [
  { name: 'context_per_slot', value: '262144' },
  { name: 'slots', value: null },
  { name: 'placement.mode', value: 'fit' },
  { name: 'placement.gpu_layers', value: null },
  { name: 'kv.k', value: 'f16' },
  { name: 'kv.v', value: 'f16' },
];

function plansFor(id: string, upstream: boolean, knobs: readonly Knob[] = LLAMA_KNOBS, facts: ProfileFacts | null = null): readonly Plan[] {
  const base = preview(knobs);
  return plansOf(valuesOf(recipe(id), fixtureFit(id), upstream), { gated: base, baseline: base }, facts);
}

/** The words with the non-breaking space of a unit read as a plain one. */
const plain = (texts: readonly string[] | null): readonly string[] | null => (texts === null ? null : texts.map((text) => text.replaceAll('\u00a0', ' ')));

const status = (plans: readonly Plan[], key: string): string | undefined => plans.find((plan) => plan.value.key === key)?.status;

describe('the values of a recipe', () => {
  it('are the file’s values, lowered where the fit lowered them, and say which', () => {
    const values = valuesOf(recipe('borealis-27b-chat'), fixtureFit('borealis-27b-chat'), false);
    expect(values.find((value) => value.key === 'context')).toMatchObject({ value: '65536', origin: 'fitted', was: '131072' });
    expect(values.find((value) => value.key === 'parallel')).toMatchObject({ value: '2', origin: 'recipe', was: null });
  });

  it('are the file’s own when no fit was worked out', () => {
    const values = valuesOf(recipe('borealis-27b-chat'), null, false);
    expect(values.find((value) => value.key === 'context')).toMatchObject({ value: '131072', origin: 'recipe' });
    expect(wasAdjusted(recipe('borealis-27b-chat'), null)).toBe(false);
  });

  it('take the upstream values over the measured ones when asked, and keep the measured one to say what changed', () => {
    const gale = recipe('gale-code-24b-long');
    const measured = valuesOf(gale, fixtureFit(gale.id), false);
    const upstream = valuesOf(gale, fixtureFit(gale.id), true);
    expect(measured.find((value) => value.key === 'kv_cache')).toMatchObject({ value: 'turbo3', origin: 'recipe' });
    expect(upstream.find((value) => value.key === 'kv_cache')).toMatchObject({ value: 'q4_0', origin: 'upstream', was: 'turbo3' });
    expect(upstream.find((value) => value.key === 'context')).toMatchObject({ value: '65536', origin: 'upstream', was: '98304' });
  });

  it('know the build a recipe needs and whether the library names values for the standard one', () => {
    expect(needOf(recipe('fjord-120b'))).toEqual({ build: 'turboquant', fallback: true });
    expect(needOf(recipe('aster-35b-a3b-balanced'))).toBeNull();
  });
});

describe('what applying a recipe stages', () => {
  it('stages the memory through its slider and every other value as a typed edit of the profile', () => {
    const plans = plansFor('aster-35b-a3b-balanced', false);
    expect(status(plans, 'context')).toBe('change');
    const staged = stagedBy(plans);
    expect(staged.context).toBe(131072);
    expect(staged.edits).toEqual([
      { field: 'placement.mode', value: 'manual' },
      { field: 'placement.gpu_layers', value: 'all' },
      { field: 'slots', value: '1' },
      { field: 'kv.k', value: 'q8_0' },
      { field: 'kv.v', value: 'q8_0' },
    ]);
    expect(changeCount(plans)).toBe(4);
  });

  it('says a value the page already has is already set, and stages nothing for it', () => {
    const plans = plansFor('aster-35b-a3b-balanced', false, [{ name: 'context_per_slot', value: '131072' }, { name: 'kv.k', value: 'q8_0' }, { name: 'kv.v', value: 'q8_0' }]);
    expect(status(plans, 'context')).toBe('same');
    expect(status(plans, 'kv_cache')).toBe('same');
    expect(stagedBy(plans).context).toBeNull();
  });

  it('lists a setting with no typed place as such and never stages it', () => {
    const plans = plansFor('aster-35b-a3b-balanced', false);
    expect(status(plans, 'batch')).toBe('unmapped');
    expect(status(plans, 'threads')).toBe('unmapped');
    expect(stagedBy(plans).edits.map((edit) => edit.field)).not.toContain('batch');
  });

  it('lists a setting the engine locks with the engine’s own reason, and one it does not declare', () => {
    const plans = plansFor('aster-35b-a3b-balanced', false, [{ name: 'context_per_slot', value: '262144', gate: 'locked' }, { name: 'kv.k', value: 'f16' }]);
    expect(plans.find((plan) => plan.value.key === 'context')).toMatchObject({ status: 'locked', detail: 'only the engine can', edits: [] });
    expect(status(plans, 'parallel')).toBe('absent');
    expect(status(plans, 'gpu_layers')).toBe('absent');
  });

  it('stages a value over a raw argument that says something else, and says which argument it replaces', () => {
    const plans = plansFor('aster-35b-a3b-balanced', false, [{ name: 'kv.k', value: 'f16', gate: 'raw' }, { name: 'kv.v', value: 'f16', gate: 'raw' }]);
    const cache = plans.find((plan) => plan.value.key === 'kv_cache');
    expect(cache).toMatchObject({ status: 'raw', detail: '-ctk' });
    expect(cache?.edits).toHaveLength(2);
    expect(changeCount(plans)).toBeGreaterThanOrEqual(1);
  });

  it('keeps a value that needs a build out of the staging when the engine build cannot take it', () => {
    const facts: ProfileFacts = {
      layers: null,
      kvTypes: [
        { value: 'q4_0', lock: null },
        { value: 'turbo3', lock: { code: 'needs_build', build: 'turboquant' } },
      ],
      options: [],
      draftModel: null,
      mtpHead: null,
      draftLayers: false,
      thinks: null,
      samplingSets: [],
      projector: null,
    };
    const measured = plansFor('gale-code-24b-long', false, LLAMA_KNOBS, facts);
    expect(measured.find((plan) => plan.value.key === 'kv_cache')).toMatchObject({ status: 'build', detail: 'turboquant', edits: [] });
    const upstream = plansFor('gale-code-24b-long', true, LLAMA_KNOBS, facts);
    expect(status(upstream, 'kv_cache')).toBe('change');
  });

  it('knows the page holds what applying would stage, and not before', () => {
    const plans = plansFor('aster-35b-a3b-balanced', false);
    const { context, edits } = stagedBy(plans);
    const expert = Object.fromEntries(edits.map((edit) => [edit.field, edit.value]));
    expect(isStaged(plans, { context: null, expert: {} })).toBe(false);
    expect(isStaged(plans, { context, expert })).toBe(true);
    expect(isStaged(plans, { context: 65536, expert })).toBe(false);
    expect(isStaged(plans, { context, expert: { ...expert, 'kv.k': 'f16' } })).toBe(false);
  });
});

describe('the words of a recipe', () => {
  it('say a measurement is a measurement, in both languages, with where it was made', () => {
    const aster = recipe('aster-35b-a3b-balanced');
    const halo = recipe('halo-e4b-small');
    expect(kindWords(aster, en)).toBe('Measured, not guaranteed');
    expect(kindWords(halo, de)).toBe('Ein Beispiel, nicht gemessen');
    expect(provenanceText(aster, en).replaceAll('\u00a0', ' ')).toBe('Measured, not guaranteed · 2026-10-12 · one 32 GB graphics card and 64 GB of system memory · llama.cpp b6871');
    expect(provenanceText(aster, de)).toContain('Gemessen, nicht garantiert · 2026-10-12');
    expect(aster.measurement.guaranteed).toBe(false);
  });

  it('say a recipe was adjusted to a smaller card, from which card to which, and what changed', () => {
    const borealis = recipe('borealis-27b-chat');
    const fit = fixtureFit(borealis.id);
    expect(wasAdjusted(borealis, fit)).toBe(true);
    expect(plain(adjustedWords(borealis, fit, 32768, en))).toEqual([
      'Adjusted to this PC.',
      'Measured on a 48 GB card; this PC has a 32 GB card.',
      'Changed: memory 128K → 64K.',
    ]);
    expect(adjustedWords(borealis, fit, 32768, de)?.[0]).toBe('An diesen PC angepasst.');
    // The card of this PC is not known: the measured one is still said.
    expect(plain(adjustedWords(borealis, fit, null, en))?.[1]).toBe('Measured on a 48 GB card.');
  });

  it('leave the card out when it is not why a value was lowered, and say so when nothing was', () => {
    const dune = recipe('dune-scout-17b');
    expect(adjustedWords(dune, fixtureFit(dune.id), 32768, en)).toEqual(['Adjusted to this PC.', 'Changed: part of the model in system memory.']);
    const aster = recipe('aster-35b-a3b-balanced');
    expect(wasAdjusted(aster, fixtureFit(aster.id))).toBe(false);
    expect(adjustedWords(aster, fixtureFit(aster.id), 32768, en)).toEqual(['Nothing had to change for this PC.']);
    expect(adjustedWords(aster, fixtureFit('nothing'), 32768, en)?.[0]).toMatch(/^Not adjusted/);
    expect(adjustedWords(aster, null, 32768, en)).toBeNull();
  });

  it('name the build a recipe needs and whether the standard one has a fallback', () => {
    const fjord = recipe('fjord-120b');
    expect(needsWords(fjord, en)).toMatchObject({ title: 'Needs the turboquant build', fallback: 'Upstream fallback available' });
    expect(needsWords(fjord, de)).toMatchObject({ title: 'Braucht den Build turboquant', fallback: 'Upstream-Ersatz vorhanden' });
    expect(needsWords(recipe('aster-35b-a3b-balanced'), en)).toBeNull();
    const without: Recipe = { ...fjord, requires: [{ ...(fjord.requires[0] ?? { build: '', reason: '', words: '', fallback: [] }), fallback_available: false, fallback: [] }] };
    expect(needsWords(without, en)?.fallback).toBe('No upstream fallback');
  });

  it('read a value the way a person says it', () => {
    expect(valueWords('context', '131072', en)).toBe('128K');
    expect(valueWords('gpu_layers', 'all', en)).toBe('All on the GPU');
    expect(valueWords('gpu_layers', 'auto', de)).toBe('Automatisch angepasst');
    expect(valueWords('gpu_layers', '1', en)).toBe('1 layer on the GPU');
    expect(valueWords('gpu_layers', '24', de)).toBe('24 Schichten auf der GPU');
    expect(valueWords('kv_cache', 'q8_0', en)).toBe('q8_0');
    expect(settingName('context', de)).toBe('Gedächtnis');
    expect(settingName('something_new', en)).toBe('Setting something_new');
    const lowered = valuesOf(recipe('borealis-27b-chat'), fixtureFit('borealis-27b-chat'), false).find((value) => value.origin === 'fitted');
    expect(lowered === undefined ? '' : loweringWords(lowered, de)).toBe('Gedächtnis 128K → 64K');
  });

  it('give the German summary where the data has one and the data’s own words where it has not', () => {
    const cedar = recipe('cedar-14b-fast');
    expect(summaryOf(cedar, de)).toBe('Klein und schnell. Lässt der GPU Platz für andere Programme.');
    expect(summaryOf(cedar, en)).toBe('Small and quick. Leaves room on the GPU for other programs.');
    expect(summaryOf({ ...cedar, summary_de: '' }, de)).toBe(cedar.summary);
  });

  it('give the size the recipe states, and nothing where it states none', () => {
    const cedar = recipe('cedar-14b-fast');
    expect(sizeWords(cedar, en)?.replaceAll('\u00a0', ' ')).toBe('9.8 GB');
    expect(sizeWords({ ...cedar, size_bytes: null }, en)).toBeNull();
  });
});

describe('which model a recipe is about', () => {
  const aster = recipe('aster-35b-a3b-balanced');

  it('is the row of the same repository or of the same file name, whether or not its weights are here', () => {
    expect(isRecipeOf(aster, row({ model_ref: aster.model }))).toBe(true);
    expect(isRecipeOf(aster, row({ file: `dir/${aster.file.toUpperCase()}` }))).toBe(true);
    expect(isRecipeOf(aster, row({ model_ref: 'other/repo' }))).toBe(false);
    expect(recipesOfRow(row({ model_ref: aster.model, available: false }), FIXTURE_RECIPES).map((found) => found.id)).toEqual([aster.id]);
  });

  it('is a model on this PC only when its weights are here', () => {
    expect(rowOfRecipe(aster, [row({ key: 'a', model_ref: aster.model, available: false })])).toBeNull();
    expect(rowOfRecipe(aster, [row({ key: 'a', model_ref: aster.model })])?.key).toBe('a');
  });

  it('puts what is not on this PC first, each group in the order of the library', () => {
    const rows = [row({ key: 'a', model_ref: aster.model }), row({ key: 'h', model_ref: recipe('halo-e4b-small').model })];
    const ids = orderedRecipes(FIXTURE_RECIPES, rows).map((found) => found.id);
    expect(ids.slice(-2)).toEqual(['aster-35b-a3b-balanced', 'halo-e4b-small']);
    expect(ids.slice(0, 2)).toEqual(['borealis-27b-chat', 'cedar-14b-fast']);
  });
});
