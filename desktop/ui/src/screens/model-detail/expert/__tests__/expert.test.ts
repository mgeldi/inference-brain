import { beforeEach, describe, expect, it } from 'vitest';

import { cancelAction, estimateAction, probePreset, readProbe, runEnd, startAction, type ProbeState } from '../../../../api/contextProbe';
import { ProfileFactsSchema, closesChoice, lockOf, type OptionLock } from '../../../../api/expert';
import { loadScenario, type Scenario } from '../../../../api/fixtureData';
import { expertPreview, factsOf, withExpertCatalog, savedArgsOf } from '../../../../api/fixtureExpert';
import { modelPreview } from '../../../../api/fixtureModelDetail';
import { ProbeFixture } from '../../../../api/fixtureProbe';
import { ProfilePreviewSchema, type KnobEdit, type ProfilePreview } from '../../../../api/preview';
import type { Dashboard, ModelRow } from '../../../../api';
import { createI18n } from '../../../../i18n';
import { fieldsFor, slotFactor } from '../../apply';
import { KNOB } from '../../knobs';
import { NOTHING_STAGED, changeKinds, editsOf } from '../../staging';
import { changeText } from '../../words';
import { ruleTitle } from '../Findings';
import { estimateOf, busy, caseCounts, highestOk, perSlotOf, probeView, reachedOf } from '../probe';
import {
  FIRST_DEPTH,
  PLACEMENTS,
  X,
  budgetOf,
  isBudget,
  kvEdits,
  kvOf,
  layersOf,
  otherLocked,
  placementEdits,
  placementOf,
  rowGate,
  ROW_KNOBS,
  samplingValues,
  speculativeOf,
  withExpertEdits,
  withStaged,
  withoutFields,
} from '../profile';
import { argsOfRow, commandParts, commandText, conflictsOf, heldArgs, joinArgs, programName, sameArgs, splitArgs } from '../raw';

let ready: Scenario;
let dashboard: Dashboard;
let document: ProfilePreview;

beforeEach(async () => {
  ready = await loadScenario('ready');
  if (ready.preview === null || ready.dashboard === null) throw new Error('the ready scenario has no preview');
  document = ready.preview;
  dashboard = ready.dashboard;
});

/** The preview of a model as the fixture daemon answers it, over the rows' own raw arguments or `args`. */
function expert(key: string, edits: readonly KnobEdit[] = [], args: readonly string[] | null = null, full = false): ProfilePreview {
  const product = withExpertCatalog(ready.product, document, { full, sliceOn: true });
  const base = modelPreview(document, { modelKey: key, edits, product, dashboard, search: '' });
  return expertPreview(base, { modelKey: key, edits, args: args ?? savedArgsOf(product, key), product, dashboard });
}

function row(key: string): ModelRow {
  const found = dashboard.models.models.find((candidate) => candidate.key === key);
  if (found === undefined) throw new Error(`no row ${key}`);
  return found;
}

const en = createI18n('en');
const de = createI18n('de');

describe('the raw arguments field', () => {
  it('splits like a command line and gives the arguments back', () => {
    expect(splitArgs('--ctx-size 131072 --no-mmap')).toEqual(['--ctx-size', '131072', '--no-mmap']);
    expect(splitArgs('  -m  "a file.gguf"   --x \'y z\' ')).toEqual(['-m', 'a file.gguf', '--x', 'y z']);
    expect(splitArgs('-p "say \\"hi\\""')).toEqual(['-p', 'say "hi"']);
    expect(splitArgs('-m C:\\models\\x.gguf')).toEqual(['-m', 'C:\\models\\x.gguf']);
    expect(splitArgs('')).toEqual([]);
    expect(splitArgs('--empty ""')).toEqual(['--empty', '']);
    for (const args of [['-a', 'b c'], ['--x', ''], ['-p', 'say "hi"'], ['-m', 'C:\\a b\\c'], ['--jinja']]) {
      expect(splitArgs(joinArgs(args))).toEqual(args);
    }
  });

  it('knows the saved arguments of a row, and when two lists are the same', () => {
    expect(argsOfRow({ args: ['-a', 'b', 3] })).toEqual(['-a', 'b']);
    expect(argsOfRow({})).toEqual([]);
    expect(argsOfRow(null)).toEqual([]);
    expect(sameArgs(['a'], ['a'])).toBe(true);
    expect(sameArgs(['a'], ['a', 'b'])).toBe(false);
  });
});

describe('precedence_ladder_order', () => {
  it('has Raw arguments, Expert, Preset and the engine default, strongest first, in both languages', () => {
    const keys = ['raw', 'expert', 'preset', 'engine'] as const;
    expect(keys.map((key) => en.t(`modelExpert.precedence.${key}`))).toEqual(['Raw arguments', 'Expert', 'Preset', 'Engine default']);
    expect(keys.map((key) => de.t(`modelExpert.precedence.${key}`))).toEqual(['Rohargumente', 'Experte', 'Voreinstellung', 'Engine-Standard']);
  });
});

describe('command_preview_strikes_overridden_flags', () => {
  it('strikes the typed flag a raw argument states again and marks the raw ones', () => {
    const preview = expert('aster-35b-a3b', [], ['--ctx-size', '131072', '--no-mmap'], true);
    const parts = commandParts(preview.effective_args, '~/runtimes/llama-cpp/bin/llama-server');
    expect(parts[0]).toEqual({ kind: 'program', text: 'llama-server' });
    expect(parts.filter((part) => part.kind === 'replaced').map((part) => part.text)).toEqual(['-c 524288']);
    expect(parts.filter((part) => part.kind === 'override').map((part) => part.text)).toEqual(['--ctx-size 131072', '--no-mmap']);
    expect(commandText(preview.effective_args, null)).not.toContain('-c 524288');
    expect(commandText(preview.effective_args, null)).toContain('--ctx-size 131072');
  });

  it('strikes nothing for a row without raw arguments, and names no program the row has none of', () => {
    const preview = expert('dune-scout-17b');
    expect(commandParts(preview.effective_args, null).some((part) => part.kind === 'replaced' || part.kind === 'override')).toBe(false);
    expect(commandParts([], null)).toEqual([]);
    expect(programName(null)).toBeNull();
    expect(programName('C:\\x\\llama-server.exe')).toBe('llama-server.exe');
  });
});

describe('raw_argument_locks_the_typed_control_and_shows_the_badge', () => {
  it('holds the knob the argument states and the row of it, and says which argument', () => {
    const preview = expert('aster-35b-a3b', [], ['--ctx-size', '131072', '--no-mmap'], true);
    const context = preview.knobs.find((knob) => knob.name === KNOB.context);
    expect(context?.gate).toEqual({ state: 'set_by_raw', arg: '--ctx-size' });
    expect(context?.source).toBe('raw');
    expect(conflictsOf(preview)).toEqual([{ kind: 'held', arg: '--ctx-size', name: KNOB.context }]);
    expect(heldArgs(preview, [KNOB.context])).toEqual(['--ctx-size']);
    expect(rowGate(preview, [KNOB.context])).toEqual({ kind: 'raw', args: ['--ctx-size'] });
  });

  it('is not held when the typed profile does not state the setting: the raw value is the launch’s, and the control is free', () => {
    const preview = expert('aster-35b-a3b', [], ['-ngl', '99']);
    const layers = preview.knobs.find((knob) => knob.name === X.gpuLayers);
    expect(layers?.gate.state).toBe('editable');
    expect(layers?.value).toBe('99');
    expect(layers?.source).toBe('raw');
    expect(layersOf(preview)).toBe(99);
    expect(conflictsOf(preview)).toEqual([]);
  });

  it('names a conflict the ladder reports in the library’s words, once', () => {
    const noted = { ...expert('dune-scout-17b'), precedence: [{ knob: 'placement', field: 'tensor_overrides', value: 'x', source: 'raw' as const, counts: false, note: 'the raw one comes later' }] };
    expect(conflictsOf(noted)).toEqual([{ kind: 'note', field: 'tensor_overrides', value: 'x', words: 'the raw one comes later' }]);
    expect(conflictsOf(null)).toEqual([]);
  });
});

describe('every_locked_knob_shows_its_reason', () => {
  it('reads the library’s sentence and link of a locked knob, and lists the locked knobs no row owns', () => {
    const preview = expert('dune-scout-17b');
    const locked = preview.knobs.find((knob) => knob.name === X.offloadRules);
    expect(locked?.gate.state).toBe('locked');
    // The offload rules are listed by the placement row and gate nothing; no row owns another locked knob here.
    expect(rowGate(preview, ROW_KNOBS.placement).kind).toBe('editable');
    expect(otherLocked(preview)).toEqual([]);
    const strange: ProfilePreview = {
      ...preview,
      knobs: [...preview.knobs, { name: 'rope.scaling', knob: 'rope', fields: ['scaling'], value: null, source: null, takes: 'off, linear or yarn', gate: { state: 'locked', reason: 'edit args', link: 'raw-args' } }],
    };
    expect(otherLocked(strange).map((knob) => knob.name)).toEqual(['rope.scaling']);
    // WIN-215: a setting the launch does not state, locked only because the typed profile has no
    // place for it, limits nothing and is not listed; once the launch states it, it is.
    const untyped = { name: 'load_mode', knob: 'load', fields: ['mode'], takes: 'a word', gate: { state: 'locked' as const, reason: 'no place', code: 'no_typed_form', link: 'raw-args' } };
    expect(otherLocked({ ...preview, knobs: [...preview.knobs, { ...untyped, value: null, source: null }] })).toEqual([]);
    expect(otherLocked({ ...preview, knobs: [...preview.knobs, { ...untyped, value: 'mmap', source: 'raw' as const }] }).map((knob) => knob.name)).toEqual(['load_mode']);
    // WIN-257: nor one whose value is the engine's own default (PolyStrata listed 18 for a bare row).
    expect(otherLocked({ ...preview, knobs: [...preview.knobs, { ...untyped, value: '0', source: 'default' as const }] })).toEqual([]);
    const row = rowGate({ ...preview, knobs: preview.knobs.map((knob) => (knob.name === 'kv.k' ? { ...knob, gate: { state: 'locked' as const, reason: 'because', link: 'engines' } } : knob)) }, ROW_KNOBS.kv);
    expect(row).toEqual({ kind: 'locked', reason: 'because', link: 'engines' });
  });

  it('says an engine without the knobs has none, and a missing preview is not read yet', () => {
    expect(rowGate(expert('cinder-27b-awq'), ROW_KNOBS.placement)).toEqual({ kind: 'absent' });
    expect(rowGate(expert('cinder-27b-awq'), ROW_KNOBS.kv).kind).toBe('editable');
    expect(rowGate(null, ROW_KNOBS.kv)).toEqual({ kind: 'unread' });
  });
});

describe('the typed profile', () => {
  it('reads the placement from the launch and writes the edits of a choice', () => {
    expect(placementOf(expert('dune-scout-17b'))).toBe('fit');
    expect(placementOf(expert('dune-scout-17b', placementEdits('gpu', 1)))).toBe('gpu');
    expect(placementOf(expert('dune-scout-17b', placementEdits('layers', 24)))).toBe('layers');
    expect(layersOf(expert('dune-scout-17b', placementEdits('layers', 24)))).toBe(24);
    expect(placementOf(expert('dune-scout-17b', placementEdits('experts', 1)))).toBe('experts');
    expect(PLACEMENTS.map((id) => placementEdits(id, 7).map((edit) => `${edit.field}=${edit.value}`))).toEqual([
      ['placement.mode=fit'],
      ['placement.mode=manual', 'placement.gpu_layers=all'],
      ['placement.mode=manual', 'placement.gpu_layers=7'],
      ['placement.mode=manual', 'placement.moe_experts_in_ram=all'],
    ]);
  });

  it('reads and writes the cache precision, for one type per side or one for both', () => {
    const full = expert('aster-35b-a3b', [], null, true);
    expect(kvOf(full)).toEqual({ both: 'q8_0', k: 'q8_0', v: 'q8_0' });
    expect(kvEdits(full, 'q4_0')).toEqual([
      { field: 'kv.k', value: 'q4_0' },
      { field: 'kv.v', value: 'q4_0' },
    ]);
    expect(kvOf(expert('aster-35b-a3b', [{ field: 'kv.k', value: 'q4_0' }], null, true)).both).toBeNull();
    const single = expert('cinder-27b-awq');
    expect(kvEdits(single, 'int8')).toEqual([{ field: 'kv', value: 'int8' }]);
  });

  it('reads speculative decoding in the profile’s words, and the reasoning budget', () => {
    const full = expert('aster-35b-a3b', [], null, true);
    expect(speculativeOf(full)).toBe('mtp');
    expect(speculativeOf(expert('aster-35b-a3b', [{ field: 'speculative.mode', value: 'draft' }], null, true))).toBe('draft');
    expect(speculativeOf(expert('dune-scout-17b'))).toBe('off');
    expect(FIRST_DEPTH).toBeGreaterThan(0);
    expect(budgetOf(full)).toBe('8192');
    expect(isBudget('8192')).toBe(true);
    expect(isBudget(' Unlimited ')).toBe(true);
    expect(isBudget('8k')).toBe(false);
    expect(isBudget('-1')).toBe(false);
    expect(samplingValues(full).map((entry) => `${entry.name} ${entry.value}`)).toEqual(['temp 0.6', 'top_p 0.95', 'top_k 20', 'min_p 0']);
  });

  it('shows the staged values before the preview answers, and takes a field back', () => {
    const base = expert('aster-35b-a3b', [], null, true);
    const staged = withExpertEdits({}, [{ field: 'kv.k', value: 'q4_0' }]);
    expect(kvOf(withStaged(base, staged)).k).toBe('q4_0');
    expect(withStaged(base, {})).toBe(base);
    expect(withStaged(null, staged)).toBeNull();
    expect(withoutFields(withExpertEdits(staged, [{ field: 'slots', value: '3' }]), ['kv.k'])).toEqual({ slots: '3' });
    expect(withExpertEdits(staged, [{ field: 'kv.k', value: 'f16' }])).toEqual({ 'kv.k': 'f16' });
  });
});

describe('staging the Expert edits', () => {
  it('puts them after the Simple choices, with a field named twice at the last value, and keeps only changes', () => {
    const baseline = expert('aster-35b-a3b', [], null, true);
    const edits = editsOf({ ...NOTHING_STAGED, preset: 'quality', expert: { 'kv.k': 'q4_0', slots: '3', 'kv.v': 'q8_0' } }, baseline, true);
    const by = new Map(edits.map((edit) => [edit.field, edit.value]));
    expect(by.get('kv.k')).toBe('q4_0');
    expect(by.get('slots')).toBe('3');
    expect(by.has('kv.v')).toBe(false);
    // The file of this row carries the MTP head, so Quality looks ahead with it: the row's launch
    // already runs `mtp`, so only the shorter draft of Quality is a change (Task PR1).
    expect(by.has('speculative.mode')).toBe(false);
    expect(by.get('speculative.depth')).toBe('2');
  });

  it('counts a value a raw argument states as a change: it moves the setting into the profile', () => {
    const baseline = expert('gale-code-24b');
    expect(baseline.knobs.find((knob) => knob.name === 'kv.k')?.source).toBe('raw');
    expect(editsOf({ ...NOTHING_STAGED, expert: { 'kv.k': 'q8_0' } }, baseline, false)).toEqual([{ field: 'kv.k', value: 'q8_0' }]);
  });

  it('calls a field the Expert view staged an Expert change, and the raw arguments one kind of their own', () => {
    const edits: KnobEdit[] = [
      { field: KNOB.context, value: '65536' },
      { field: 'kv.k', value: 'q4_0' },
      { field: 'slots', value: '3' },
    ];
    expect(changeKinds(edits)).toEqual(['context', 'preset']);
    expect(changeKinds(edits, { ...NOTHING_STAGED, expert: { 'kv.k': 'q4_0', slots: '3' }, args: ['--x'] })).toEqual(['context', 'expert', 'raw']);
    expect(changeKinds([], { ...NOTHING_STAGED, args: ['--x'] })).toEqual(['raw']);
    expect(changeText(en, { kind: 'expert', from: null, to: '', preset: null, thinking: null, vision: null, count: 1 })).toBe('1 expert setting');
    expect(changeText(en, { kind: 'expert', from: null, to: '', preset: null, thinking: null, vision: null, count: 2 })).toBe('2 expert settings');
    expect(changeText(de, { kind: 'raw', from: null, to: '', preset: null, thinking: null, vision: null })).toBe('Rohargumente geändert');
  });

  it('writes the typed arguments into `args`, after what a lift takes out of them', () => {
    const catalog = { fields: {}, context: 65_536 };
    const edit: KnobEdit[] = [{ field: 'kv.k', value: 'q4_0' }];
    const rowOf = row('aster-35b-a3b');
    expect(fieldsFor({ row: rowOf, catalog, edits: [], lift: null, args: ['--no-mmap'] })).toEqual({ args: ['--no-mmap'] });
    expect(fieldsFor({ row: rowOf, catalog, edits: edit, lift: null })).not.toHaveProperty('args');
    const lifted = fieldsFor({ row: rowOf, catalog, edits: edit, lift: { from: ['-ctk', 'q8_0', '--jinja'], to: ['--jinja'], lifted: ['-ctk q8_0'] }, args: ['-ctk', 'q8_0', '--jinja', '--no-mmap'] });
    expect(lifted).toMatchObject({ args: ['--jinja', '--no-mmap'] });
    expect(slotFactor(rowOf)).toBe(1);
  });

  it('writes a count as a number and a word as text, as the catalog takes them', () => {
    const catalog = { fields: {}, context: 65_536 };
    const edits: KnobEdit[] = [
      { field: 'placement.mode', value: 'manual' },
      { field: 'placement.gpu_layers', value: '24' },
      { field: 'placement.moe_experts_in_ram', value: 'all' },
      { field: 'sampling.top_k', value: '20' },
    ];
    const fields = fieldsFor({ row: row('aster-35b-a3b'), catalog, edits, lift: null });
    expect(fields).toEqual({ profile: { placement: { mode: 'manual', gpu_layers: 24, moe_experts_in_ram: 'all' }, sampling: { top_k: '20' } } });
  });
});

describe('warnings_render_with_their_codes_and_words', () => {
  it('has the rules of the model file, by number, with the library’s detail and reason', () => {
    const asked: KnobEdit[] = [
      { field: 'kv.k', value: 'q8_0' },
      { field: 'kv.v', value: 'q8_0' },
      { field: 'speculative.mode', value: 'mtp' },
    ];
    const warnings = expert('gale-code-24b', asked).warnings;
    expect(warnings.map((warning) => warning.rule)).toEqual(['R-02', 'R-10']);
    expect(warnings[0]?.detail).toContain('head size 80');
    expect(warnings[0]?.why).toContain('must divide the attention head size');
    expect(expert('aster-35b-a3b', asked).warnings).toEqual([]);
    expect(expert('dune-scout-17b').warnings).toEqual([]);
  });

  it('has a plain title for a rule the page knows and a neutral one for any other, in both languages', () => {
    expect(ruleTitle(en, 'R-02')).toBe('The cache type does not divide the head size');
    expect(ruleTitle(en, 'R-10')).toBe('The model file may have no MTP head');
    expect(ruleTitle(en, 'R-09')).toBe('Check this setting');
    expect(ruleTitle(de, 'R-09')).toBe('Diese Einstellung prüfen');
  });
});

describe('an option the library cannot tell of stays choosable', () => {
  const verdicts: readonly OptionLock[] = [{ code: 'needs_build', build: null }, { code: 'needs_build', build: 'turbo' }, { code: 'no_draft_model' }, { code: 'unsupported' }];

  it('closes a choice for a verdict and not for "cannot tell" or no lock', () => {
    for (const lock of verdicts) expect(closesChoice(lock), lock.code).toBe(true);
    expect(closesChoice({ code: 'unknown' })).toBe(false);
    expect(closesChoice(null)).toBe(false);
  });

  it('reads a code a newer shell writes as "cannot tell", which does not close the choice', () => {
    const facts = ProfileFactsSchema.parse({ draft_model: null, options: [{ field: 'kv.k', value: 'turbo9', lock: { code: 'from_the_future' } }] });
    expect(lockOf(facts, 'kv.k', 'turbo9')).toEqual({ code: 'unknown' });
    expect(closesChoice(lockOf(facts, 'kv.k', 'turbo9'))).toBe(false);
  });

  it('has a sparse fixture with a type the build files cannot say anything of, beside the locked ones', () => {
    const sparse = factsOf('aster-35b-a3b', 'llama-cpp', true);
    expect(lockOf(sparse, 'kv.k', 'turbo4')).toEqual({ code: 'unknown' });
    expect(closesChoice(lockOf(sparse, 'kv.k', 'turbo3'))).toBe(true);
    expect(sparse.kvTypes.find((type) => type.value === 'turbo4')?.lock).toEqual({ code: 'unknown' });
  });
});

describe('the fixture answers what the wire documents say', () => {
  it('reads every preview of every model of the scenario with the schema', () => {
    for (const model of dashboard.models.models) {
      const preview = expert(model.key, [{ field: 'kv', value: 'q8_0' }]);
      expect(ProfilePreviewSchema.safeParse(JSON.parse(JSON.stringify(preview))).success, model.key).toBe(true);
    }
  });

  it('lifts a raw cache argument into the profile when a typed edit states it, as the row’s preview says before saving', () => {
    const preview = expert('gale-code-24b', [{ field: 'kv.k', value: 'q4_0' }]);
    expect(preview.lift_required).toEqual({ from: ['--jinja', '-ctk', 'q8_0', '-ctv', 'q8_0'], to: ['--jinja', '-ctv', 'q8_0'], lifted: ['-ctk q8_0'] });
    expect(preview.identity_change?.profile_id.changed).toBe(true);
    expect(expert('gale-code-24b').lift_required).toBeNull();
  });

  it('has the file facts of a model, and none for one the fixture has not read', () => {
    expect(factsOf('aster-35b-a3b', 'llama-cpp')).toMatchObject({ layers: 48, mtpHead: true, thinks: true });
    expect(factsOf('aster-35b-a3b', 'llama-cpp').kvTypes.find((type) => type.value === 'turbo3')?.lock).toEqual({ code: 'needs_build', build: 'turboquant' });
    expect(factsOf('halo-e4b', 'freetoken')).toMatchObject({ layers: null, mtpHead: null, thinks: null, kvTypes: [], samplingSets: [] });
  });
});

// --- the context probe ---------------------------------------------------------------------------

const ACTIVE = { id: 3, model: 'aster-35b-a3b', preset: 'balanced', profile: 'quick', status: 'running', current_context: 196_608, completed_cases: 2, ok_cases: 2, failed_cases: 0, last_case_context: 131_072, last_reported_context: 131_072, last_case_status: 'ok', output_dir: '/x/context-probe-1' };
const ESTIMATE = { model: 'aster-35b-a3b', preset: 'balanced', configured_context: 262_144, metadata_context: 262_144, estimated_context: 217_088, confidence: 'metadata', kv_mib_per_token: 0.0625, safety_margin_mib: 614 };
const CASES = [
  { requested_context: 131_072, reported_context: 131_072, status: 'ok', ready_model_mib: 27_000, after_model_mib: 27_500, decode_tps: 60.25, draft_acceptance: null, log: '/x/1.log' },
  { requested_context: 229_376, reported_context: 229_376, status: 'ok', ready_model_mib: 28_000, after_model_mib: 28_500, decode_tps: 58.1, draft_acceptance: '0.62', log: '/x/2.log' },
  { requested_context: 262_144, reported_context: null, status: 'load_failed', ready_model_mib: null, after_model_mib: null, decode_tps: null, draft_acceptance: null, log: '/x/3.log' },
];
const RUN = { id: 3, model: 'aster-35b-a3b', preset: 'balanced', profile: 'deep', status: 'completed', output_dir: '/x/context-probe-1', recommended_context: 217_088, can_apply: true, rows: CASES };

function state(parts: { active?: unknown; last_estimate?: unknown; last_result?: unknown }): ProbeState {
  return readProbe({ active: parts.active ?? null, last_estimate: parts.last_estimate ?? null, last_result: parts.last_result ?? null, output_root: '/x' });
}

describe('probe_state_machine_idle_estimating_running_done_failed', () => {
  const key = 'aster-35b-a3b';

  it('is idle when nothing is known of this model, whatever is known of another', () => {
    expect(probeView(state({}), key)).toEqual({ kind: 'idle' });
    expect(probeView(state({ last_result: { ...RUN, model: 'other' } }), key)).toEqual({ kind: 'idle' });
    expect(probeView(readProbe(null), key)).toEqual({ kind: 'idle' });
  });

  it('follows the probe that runs: queued and estimating, running, cancelling', () => {
    expect(probeView(state({ active: { ...ACTIVE, status: 'queued' } }), key).kind).toBe('estimating');
    expect(probeView(state({ active: { ...ACTIVE, status: 'estimating' } }), key).kind).toBe('estimating');
    expect(probeView(state({ active: ACTIVE }), key).kind).toBe('running');
    expect(probeView(state({ active: { ...ACTIVE, status: 'cancelling' } }), key).kind).toBe('cancelling');
    expect(busy(state({ active: ACTIVE }))).toBe(true);
    expect(busy(state({}))).toBe(false);
  });

  it('puts a probe that runs before a result, and a probe of another model as the daemon being occupied', () => {
    expect(probeView(state({ active: ACTIVE, last_result: RUN }), key).kind).toBe('running');
    expect(probeView(state({ active: { ...ACTIVE, model: 'dune-scout-17b' }, last_result: RUN }), key)).toEqual({ kind: 'elsewhere', model: 'dune-scout-17b' });
  });

  it('ends done with the recommendation, or failed with why', () => {
    const done = probeView(state({ last_result: RUN }), key);
    expect(done).toMatchObject({ kind: 'done', recommended: 217_088 });
    expect(probeView(state({ last_result: { ...RUN, can_apply: false } }), key)).toMatchObject({ kind: 'done', recommended: null });
    expect(probeView(state({ last_result: { ...RUN, status: 'cancelled' } }), key)).toMatchObject({ kind: 'failed', end: { kind: 'cancelled' } });
    expect(probeView(state({ last_result: { ...RUN, status: 'failed: the model did not load again', recommended_context: null, can_apply: false } }), key)).toMatchObject({
      kind: 'failed',
      end: { kind: 'failed', reason: 'the model did not load again' },
    });
    expect(runEnd('completed')).toEqual({ kind: 'completed' });
    expect(runEnd('failed')).toEqual({ kind: 'failed', reason: '' });
  });

  it('reads the estimate of this model only', () => {
    expect(estimateOf(state({ last_estimate: ESTIMATE }), key)?.estimated_context).toBe(217_088);
    expect(estimateOf(state({ last_estimate: ESTIMATE }), 'other')).toBeNull();
    expect(estimateOf(state({}), key)).toBeNull();
  });

  it('reads what the daemon sends tolerantly: an unknown word is `unknown`, a part that does not read is nothing', () => {
    const odd = state({ active: { ...ACTIVE, status: 'resting' }, last_estimate: { model: 3 }, last_result: 'nope' });
    expect(odd.active?.status).toBe('unknown');
    expect(odd.estimate).toBeNull();
    expect(odd.result).toBeNull();
  });

  it('reads the facts of a result: the cases that worked, the highest, the slider value of a recommendation', () => {
    const result = state({ last_result: RUN }).result;
    if (result === null) throw new Error('the run does not read');
    expect(caseCounts(result)).toEqual({ ok: 2, total: 3 });
    const best = highestOk(result);
    expect(best === null ? null : reachedOf(best)).toBe(229_376);
    expect(highestOk({ ...result, rows: [] })).toBeNull();
    // The recommendation is a total; the slider counts per slot, as the daemon's apply divides it.
    expect(perSlotOf(217_088, 1)).toBe(217_088);
    expect(perSlotOf(217_088, 2)).toBe(108_544);
    expect(perSlotOf(10, 4)).toBe(2);
    expect(perSlotOf(1, 4)).toBe(1);
  });
});

describe('the probe actions', () => {
  it('are typed control actions that name the model and its preset, and no route', () => {
    expect(estimateAction('m', 'fast')).toEqual({ action: 'control', command: { action: 'context_probe', op: 'estimate', model: 'm', preset: 'fast' } });
    expect(startAction('m', 'fast', 'deep')).toEqual({ action: 'control', command: { action: 'context_probe', op: 'start', model: 'm', preset: 'fast', depth: 'deep' } });
    expect(cancelAction()).toEqual({ action: 'control', command: { action: 'context_probe', op: 'cancel' } });
    for (const action of [estimateAction('m', 'fast'), startAction('m', 'fast', 'quick'), cancelAction()]) {
      expect(JSON.stringify(action)).not.toContain('/context-probe');
      expect(JSON.stringify(action)).not.toContain('"request"');
    }
  });

  it('load the model with the preset it runs with, else the catalog’s default, else the daemon’s', () => {
    expect(probePreset('m', { model: 'm', preset: 'fast' }, 'quality')).toBe('fast');
    // Another model runs: its preset is not this model's choice.
    expect(probePreset('m', { model: 'other', preset: 'fast' }, 'quality')).toBe('quality');
    expect(probePreset('m', { model: null, preset: null }, ' quality ')).toBe('quality');
    expect(probePreset('m', { model: 'm', preset: '' }, undefined)).toBe('balanced');
    expect(probePreset('m', { model: null, preset: null }, 7)).toBe('balanced');
  });

  it('are played by the fixture with the daemon’s states in between', () => {
    const jobs: string[] = [];
    const later: (() => void)[] = [];
    let shown = 0;
    const probe = new ProbeFixture('none', 'aster-35b-a3b');
    const host = {
      running: () => 'aster-35b-a3b',
      refusal: () => null,
      newJob: (label: string, status: string) => {
        jobs.push(`${label} ${status}`);
        return { id: `job-${String(jobs.length)}` } as never;
      },
      later: (_ms: number, work: () => void) => {
        later.push(work);
      },
      show: () => {
        shown += 1;
      },
    };
    expect(probe.play(host, estimateAction('aster-35b-a3b', 'balanced'))).toBe('job-1');
    expect(probe.state.last_estimate).toMatchObject({ estimated_context: 217_088 });
    expect(probe.play(host, startAction('aster-35b-a3b', 'balanced', 'quick'))).toBe('job-2');
    expect(probeView(readProbe(probe.state as never), 'aster-35b-a3b').kind).toBe('estimating');
    expect(probe.play(host, startAction('aster-35b-a3b', 'balanced', 'quick'))).toBe('job-3');
    expect(jobs[2]).toContain('failed');
    let guard = 0;
    while (later.length > 0 && guard < 20) {
      later.shift()?.();
      guard += 1;
    }
    expect(probeView(readProbe(probe.state as never), 'aster-35b-a3b')).toMatchObject({ kind: 'done', recommended: 217_088 });
    expect(shown).toBeGreaterThan(3);
    expect(probe.play(host, { action: 'refresh' })).toBeNull();
  });
});

describe('an embedded script in the effective command', () => {
  it('is drawn as its length, and the copy keeps it whole', () => {
    // The Strata page drew 15,900 characters of the launch adapter's Python source.
    const script = `import sys\n${'x = 1\n'.repeat(60)}`;
    const spans = [
      { text: '-c', source: 'default', struck: false },
      { text: script, source: 'default', struck: false },
      { text: '--port', source: 'default', struck: false },
    ] as unknown as Parameters<typeof commandParts>[0];
    const parts = commandParts(spans, 'python.exe', (chars) => `(embedded script, ${String(chars)} characters)`);
    expect(parts.map((part) => part.text)).toEqual(['python.exe', '-c', `(embedded script, ${String(script.length)} characters)`, '--port']);
    expect(commandText(spans, 'python.exe')).toContain(script);
  });
});
