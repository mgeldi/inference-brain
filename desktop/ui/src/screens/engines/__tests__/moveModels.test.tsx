import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it, vi } from 'vitest';
import type { ReactNode } from 'react';

import type { JobSnapshot, ProductSnapshot } from '../../../api';
import { engineFacts, ownStrata, installedStrata, withConfigured, withPlatform } from '../../../api/fixtureEngines';
import { loadScenario } from '../../../api/fixtureData';
import { playMoveModels, shadowedRows, type MoveHost } from '../../../api/fixtureMoveModels';
import { createI18n } from '../../../i18n';
import { I18nProvider } from '../../../i18n/react';
import { TooltipProvider } from '../../../components/ui/Tooltip';
import { BuildCard } from '../BuildCard';
import type { Outcome } from '../jobs';
import { overview, type Build, type Overview } from '../model';
import {
  keptLines,
  moveAction,
  moveNames,
  moveReport,
  moveSources,
  moveTarget,
  moveThenRemove,
  stayLead,
  stayTone,
} from '../moveModels';
import { inUseTotal } from '../removalWords';

// EN5: moving every model of one build onto another. These tests hold what the window decides around
// `move_models` — the build the models go to, the builds a card takes models from, what the job's
// result says, and the flow of "move, then remove" that stops when a row stays — and the words in both
// languages. The fixture service that answers the action in the specs is held to the product's own
// cases (`src/product/service/move_models_tests.rs`) here too.

const noop = (): void => undefined;

function draw(node: ReactNode, language: 'en' | 'de'): string {
  return renderToStaticMarkup(
    <I18nProvider language={language}>
      <TooltipProvider>{node}</TooltipProvider>
    </I18nProvider>,
  );
}

/** The owner's PC: their own `strata` with `models` models on it, and the tested Strata Inference Brain installed beside it. */
async function owner(models = 3): Promise<{ product: ProductSnapshot; view: Overview; dashboard: Awaited<ReturnType<typeof loadScenario>>['dashboard'] }> {
  const loaded = await loadScenario('ready');
  const product = withConfigured(withPlatform(loaded.product, 'linux'), 'configured', models, true);
  const view = overview({ product, dashboard: loaded.dashboard, facts: engineFacts(product, 'linux', false) });
  return { product, view, dashboard: loaded.dashboard };
}

function buildsOf(view: Overview): Build[] {
  return view.families.flatMap((family) => family.rows.filter((row): row is Build => row.kind === 'build'));
}

function buildOf(view: Overview, id: string): Build {
  const found = buildsOf(view).find((build) => build.runtime.id === id);
  if (found === undefined) throw new Error(`no build ${id}`);
  return found;
}

function outcome(status: JobSnapshot['status'], result: JobSnapshot['result'], words = 'the service said something'): Outcome {
  const job: JobSnapshot = {
    id: 'job-1',
    label: 'move_models',
    stage: 'complete',
    status,
    progress: null,
    downloaded_bytes: 0,
    total_bytes: null,
    message: '',
    log_path: '',
    error: status === 'succeeded' ? null : words,
    result,
    setup: null,
  };
  return { ok: status === 'succeeded', words: status === 'succeeded' ? '' : words, job };
}

describe('the owner’s PC of the fixture', () => {
  it('has its own Strata with the models on it and the tested one registered beside it, by the label an install gives', async () => {
    const { product, view } = await owner(3);
    const own = buildOf(view, 'strata');
    const installed = buildOf(view, 'strata-0.9.2');
    expect(own.models).toBe(4);
    expect(own.runtime.ownership).toBe('configured');
    expect(installed.models).toBe(0);
    expect(installed.runtime.ownership).toBe('managed');
    expect(installed.runtime.label).toBe('Strata 0.9.2 (cuda13)');
    // Every model of the owner's Strata is a Strata model: a row of another kind cannot sit on it.
    const rows = product.catalog.models.filter((row) => row.runtime_id === 'strata');
    expect(rows.map((row) => row.backend)).toEqual(['strata', 'strata', 'strata', 'strata']);
  });

  it('is asked for by the page’s query', () => {
    expect(ownStrata('?facts=configured&ownstrata=3')).toBe(3);
    expect(ownStrata('?ownstrata=1')).toBe(1);
    expect(ownStrata('?facts=configured')).toBe(0);
    expect(ownStrata('?ownstrata=many')).toBe(0);
    expect(installedStrata('?installed=strata')).toBe(true);
    expect(installedStrata('?installed=other')).toBe(false);
    expect([...shadowedRows('?shadowed=halo-e4b,borealis-27b')]).toEqual(['halo-e4b', 'borealis-27b']);
    expect(shadowedRows('?x=1').size).toBe(0);
  });
});

describe('the build the models of a removed engine go to', () => {
  it('is a build of the same kind that works, the one Inference Brain looks after first', async () => {
    const { view } = await owner();
    const own = buildOf(view, 'strata');
    expect(moveTarget(own, buildsOf(view))?.runtime.id).toBe('strata-0.9.2');
    // Never the build itself, and never a build of another kind (PolyStrata is not Strata).
    const installed = buildOf(view, 'strata-0.9.2');
    expect(moveTarget(installed, buildsOf(view))?.runtime.id).toBe('strata');
    expect(moveTarget(own, buildsOf(view).filter((build) => build.runtime.id !== 'strata-0.9.2'))).toBeNull();
  });

  it('is the first of several when none is managed, and never one whose program is gone', async () => {
    const { view } = await owner();
    const base = buildOf(view, 'strata');
    const adopted = (id: string): Build => ({ ...base, key: id, runtime: { ...base.runtime, id, ownership: 'adopted' } });
    const [first, second, third] = [adopted('one'), adopted('two'), adopted('three')];
    const broken = (build: Build): Build => ({ ...build, status: 'broken' });
    expect(moveTarget(first, [first, second, third])?.runtime.id).toBe('two');
    expect(moveTarget(first, [first, broken(second), third])?.runtime.id).toBe('three');
    expect(moveTarget(first, [first, broken(second)])).toBeNull();
  });
});

describe('the builds a card takes models from', () => {
  it('are the other builds of its kind with models on them', async () => {
    const { view } = await owner();
    const builds = buildsOf(view);
    expect(moveSources(buildOf(view, 'strata-0.9.2'), builds).map((build) => build.runtime.id)).toEqual(['strata']);
    // The build that has the models has no one to take them from, and a build of another kind is not a source.
    expect(moveSources(buildOf(view, 'strata'), builds)).toEqual([]);
    expect(moveSources(buildOf(view, 'ninfer'), builds)).toEqual([]);
  });

  it('include a build whose program is gone, and are none for a build that does not work', async () => {
    const { view } = await owner();
    const builds = buildsOf(view);
    const installed = buildOf(view, 'strata-0.9.2');
    const lost = builds.map((build): Build => (build.runtime.id === 'strata' ? { ...build, status: 'broken' } : build));
    expect(moveSources(installed, lost).map((build) => build.runtime.id)).toEqual(['strata']);
    expect(moveSources({ ...installed, status: 'broken' }, builds)).toEqual([]);
  });
});

describe('the names a move is worded with', () => {
  it('are the engine as the window calls it, told apart by version when two builds read the same', async () => {
    const { view } = await owner();
    const en = createI18n('en');
    const own = buildOf(view, 'strata');
    const installed = buildOf(view, 'strata-0.9.2');
    expect(moveNames(own, installed, 'Strata', en)).toEqual({ source: 'Strata', target: 'Strata (cuda13)' });
    const same = { ...installed, runtime: { ...installed.runtime, label: 'Strata', version: '0.9.2' } };
    expect(moveNames(own, same, 'Strata', en)).toEqual({ source: 'Strata 0.1.55', target: 'Strata 0.9.2' });
  });
});

describe('what the job of a move says', () => {
  it('is the rows that moved, the rows that stay and the model that runs', () => {
    const report = moveReport(outcome('succeeded', { from: 'a', to: 'b', moved: ['x', 'y'], kept: [{ model: 'z', code: 'shadowed' }], running: ['x'] }));
    expect(report).toEqual({ kind: 'moved', moved: ['x', 'y'], kept: [{ model: 'z', code: 'shadowed' }], running: ['x'] });
  });

  it('is the list of a move where no row could go, by the code the service gives', () => {
    const kept = [{ model: 'x', code: 'cannot_read' }];
    expect(moveReport(outcome('failed', { error_code: 'models_kept', from: 'a', to: 'b', kept }))).toEqual({ kind: 'stayed', kept });
    expect(moveReport(outcome('failed', { error_code: 'no_models' }))).toEqual({ kind: 'nothing' });
  });

  it('is the service’s own words for a failure it has no code for, and for a result it cannot read', () => {
    expect(moveReport(outcome('failed', null, "runtime `x` is not registered"))).toEqual({ kind: 'failed', words: "runtime `x` is not registered" });
    expect(moveReport(outcome('failed', { error_code: 'same_runtime' }, 'where they run already'))).toEqual({ kind: 'failed', words: 'where they run already' });
    expect(moveReport(outcome('succeeded', { moved: 'x' }))).toEqual({ kind: 'moved', moved: [], kept: [], running: [] });
  });

  it('counts the models of a refused removal in full, not the rows it names', () => {
    const refused = outcome('failed', { error_code: 'runtime_in_use', models: ['a', 'b'], total: 11 });
    expect(inUseTotal(refused.job)).toBe(11);
    expect(inUseTotal(outcome('failed', { error_code: 'configured_files' }).job)).toBeNull();
    expect(inUseTotal(outcome('succeeded', { error_code: 'runtime_in_use', total: 2 }).job)).toBeNull();
    expect(inUseTotal(null)).toBeNull();
  });
});

describe('move, then remove', () => {
  const done = outcome('succeeded', null);
  const moved = (kept: readonly { model: string; code: string }[] = []): Outcome => outcome('succeeded', { moved: ['a', 'b', 'c'], kept, running: [] });

  it('removes the build once every model has moved', async () => {
    const remove = vi.fn(() => Promise.resolve(done));
    const end = await moveThenRemove(() => Promise.resolve(moved()), remove);
    expect(end).toEqual({ kind: 'removed', moved: 3 });
    expect(remove).toHaveBeenCalledOnce();
  });

  it('does not remove a build a row still runs on, and hands back the rows that stay', async () => {
    const remove = vi.fn(() => Promise.resolve(done));
    const kept = [{ model: 'c', code: 'shadowed' }];
    expect(await moveThenRemove(() => Promise.resolve(moved(kept)), remove)).toEqual({ kind: 'stay', moved: 3, kept });
    const none = outcome('failed', { error_code: 'models_kept', kept });
    expect(await moveThenRemove(() => Promise.resolve(none), remove)).toEqual({ kind: 'stay', moved: 0, kept });
    expect(remove).not.toHaveBeenCalled();
  });

  it('goes on to the removal when nothing runs on the build any more, and stops at a failure of the move', async () => {
    const remove = vi.fn(() => Promise.resolve(done));
    expect(await moveThenRemove(() => Promise.resolve(outcome('failed', { error_code: 'no_models' })), remove)).toEqual({ kind: 'removed', moved: 0 });
    expect(remove).toHaveBeenCalledOnce();
    const again = vi.fn(() => Promise.resolve(done));
    expect(await moveThenRemove(() => Promise.resolve(outcome('failed', null, 'the program is gone')), again)).toEqual({ kind: 'move-failed', words: 'the program is gone' });
    expect(again).not.toHaveBeenCalled();
  });

  it('hands back the removal that was refused after the models moved', async () => {
    const refused = outcome('failed', { error_code: 'configured_in_overlay' });
    const end = await moveThenRemove(() => Promise.resolve(moved()), () => Promise.resolve(refused));
    expect(end).toEqual({ kind: 'remove-failed', moved: 3, outcome: refused });
  });
});

describe('the action and the words', () => {
  it('names both runtimes by their id', async () => {
    const { view } = await owner();
    expect(moveAction(buildOf(view, 'strata'), buildOf(view, 'strata-0.9.2'))).toEqual({ action: 'move_models', from: 'strata', to: 'strata-0.9.2' });
  });

  it('say the offer of the remove dialog and of the card in English and German', () => {
    const en = createI18n('en');
    const de = createI18n('de');
    expect(en.t('engines.remove.move', { count: 11, target: 'Strata (cuda13)' })).toBe('Move all 11 to Strata (cuda13) and remove');
    expect(de.t('engines.remove.move', { count: 11, target: 'Strata (cuda13)' })).toBe('Alle 11 auf Strata (cuda13) umziehen und entfernen');
    expect(en.t('engines.action.moveHere', { source: 'Strata' })).toBe('Move models here from Strata');
    expect(de.t('engines.action.moveHere', { source: 'Strata' })).toBe('Modelle von Strata hierher umziehen');
  });

  it('say in the confirm that each model keeps its settings and that a running model changes at its next start', () => {
    for (const language of ['en', 'de'] as const) {
      const i18n = createI18n(language);
      const body = i18n.t('engines.move.body', { target: 'Strata (cuda13)' });
      expect(body).toContain('Strata (cuda13)');
      expect(body).toBe(
        language === 'en'
          ? 'Each model keeps its settings. A model that is running changes to Strata (cuda13) at its next start; nothing is stopped.'
          : 'Jedes Modell behält seine Einstellungen. Ein laufendes Modell wechselt erst bei seinem nächsten Start auf Strata (cuda13); nichts wird gestoppt.',
      );
      expect(i18n.tn('engines.move.title', 1, { source: 'Strata', target: 'Strata (cuda13)' })).toContain('1');
      expect(i18n.tn('engines.move.title', 11, { source: 'Strata', target: 'Strata (cuda13)' })).toContain('11');
    }
    expect(createI18n('en').tn('engines.move.title', 11, { source: 'Strata', target: 'Strata (cuda13)' })).toBe('Move 11 models from Strata to Strata (cuda13)?');
    expect(createI18n('de').tn('engines.move.title', 1, { source: 'Strata', target: 'Strata (cuda13)' })).toBe('1 Modell von Strata auf Strata (cuda13) umziehen?');
  });

  it('list the rows that stay by the name the Models screen shows, with the reason of each code', () => {
    const names = new Map([['halo-e4b', 'Halo E4B']]);
    const kept = [
      { model: 'halo-e4b', code: 'shadowed' },
      { model: 'unknown-row', code: 'cannot_read' },
      { model: 'odd', code: 'from_the_future' },
    ];
    expect(keptLines(kept, createI18n('en'), names)).toEqual([
      { name: 'Halo E4B', reason: 'Defined in your own catalog (catalog.toml), which this app does not change' },
      { name: 'unknown-row', reason: 'The new engine cannot read its model file' },
      { name: 'odd', reason: 'Stays where it is' },
    ]);
    expect(keptLines(kept, createI18n('de'), names).map((line) => line.reason)).toEqual([
      'Steht in deinem eigenen Katalog (catalog.toml), den diese App nicht ändert',
      'Die neue Engine kann die Modelldatei nicht lesen',
      'Bleibt, wo es ist',
    ]);
  });

  it('say how many went before the list of the rows that stay', () => {
    expect(stayLead(createI18n('en'), 0, 'Strata (cuda13)')).toBe('No model could move to Strata (cuda13). They stay where they are:');
    expect(stayLead(createI18n('en'), 2, 'Strata (cuda13)')).toBe('2 models moved to Strata (cuda13). These stay where they are:');
    expect(stayLead(createI18n('de'), 1, 'Strata (cuda13)')).toBe('1 Modell ist auf Strata (cuda13) umgezogen. Diese bleiben, wo sie sind:');
    expect(stayLead(createI18n('de'), 0, 'Strata (cuda13)')).toBe('Kein Modell konnte auf Strata (cuda13) umziehen. Sie bleiben, wo sie sind:');
    // A warning while some rows went, an error when none could.
    expect(stayTone(0)).toBe('error');
    expect(stayTone(2)).toBe('warn');
  });
});

describe('the card of a build that can take models', () => {
  function panel(product: ProductSnapshot, build: Build, sources: readonly Build[], language: 'en' | 'de'): string {
    return draw(
      <BuildCard build={build} family="Strata" product={product} job={null} onRepair={noop} onSwitch={noop} onCheckAgain={noop} onCancel={noop} onRemove={noop} sources={sources} onMove={noop} />,
      language,
    );
  }

  it('offers one action per build it can take models from, named by that build', async () => {
    const { product, view } = await owner();
    const installed = buildOf(view, 'strata-0.9.2');
    const sources = moveSources(installed, buildsOf(view));
    expect(panel(product, installed, sources, 'en')).toContain('Move models here from Strata');
    expect(panel(product, installed, sources, 'de')).toContain('Modelle von Strata hierher umziehen');
  });

  it('offers nothing when there is no build to take models from', async () => {
    const { product, view } = await owner();
    const own = buildOf(view, 'strata');
    expect(panel(product, own, [], 'en')).not.toContain('Move models here');
    expect(panel(product, own, [], 'de')).not.toContain('hierher umziehen');
  });
});

// --- the fixture service ------------------------------------------------------------------------------

/** A host over a product held in memory, recording the jobs it makes and the rows it shows moved. */
function hostOf(start: ProductSnapshot, options: { readonly running?: string | null; readonly shadowed?: readonly string[] } = {}) {
  let product = start;
  const jobs: { label: string; status: JobSnapshot['status']; outcome: { result?: unknown; error?: string } }[] = [];
  const shown: { keys: readonly string[]; runtime: string }[] = [];
  const host: MoveHost = {
    product: () => product,
    setProduct: (next) => {
      product = next;
    },
    running: () => options.running ?? null,
    moved: (keys, runtime) => {
      shown.push({ keys, runtime: runtime.id });
    },
    shadowed: () => new Set(options.shadowed ?? []),
    refusal: () => null,
    newJob: (label, status, result = {}) => {
      jobs.push({ label, status, outcome: result });
      return { id: `job-${String(jobs.length)}`, label, stage: 'complete', status, progress: null, downloaded_bytes: 0, total_bytes: null, message: '', log_path: '', error: result.error ?? null, result: result.result ?? null, setup: null };
    },
  };
  return { host, jobs, shown, product: () => product };
}

function runtimeOf(product: ProductSnapshot, key: string): string | undefined {
  return product.catalog.models.find((row) => row.key === key)?.runtime_id;
}

describe('the fixture’s move answers as the product service does', () => {
  it('moves every row of the runtime in one change and says which rows, and which one runs', async () => {
    const { product } = await owner(3);
    const rig = hostOf(product, { running: 'ember-flash' });
    const id = playMoveModels(rig.host, { action: 'move_models', from: 'strata', to: 'strata-0.9.2' });
    expect(id).toBe('job-1');
    const job = rig.jobs[0];
    expect(job?.status).toBe('succeeded');
    expect(job?.outcome.result).toEqual({
      from: 'strata',
      to: 'strata-0.9.2',
      backend: 'strata',
      moved: ['borealis-27b', 'ember-flash', 'halo-e4b', 'strata-swift-1-5-iq3-s'],
      kept: [],
      running: ['ember-flash'],
    });
    for (const key of ['borealis-27b', 'ember-flash', 'halo-e4b', 'strata-swift-1-5-iq3-s']) expect(runtimeOf(rig.product(), key)).toBe('strata-0.9.2');
    // Rows of other runtimes are as they were, and the served list shows the moved ones on the new runtime.
    expect(runtimeOf(rig.product(), 'aster-35b-a3b')).toBe('llama-cpp');
    expect(rig.shown).toEqual([{ keys: ['borealis-27b', 'ember-flash', 'halo-e4b', 'strata-swift-1-5-iq3-s'], runtime: 'strata-0.9.2' }]);
  });

  it('keeps a row the user’s own catalog defines, with its code, and moves the others', async () => {
    const { product } = await owner(3);
    const rig = hostOf(product, { shadowed: ['halo-e4b'] });
    playMoveModels(rig.host, { action: 'move_models', from: 'strata', to: 'strata-0.9.2' });
    expect(rig.jobs[0]?.outcome.result).toMatchObject({ moved: ['borealis-27b', 'ember-flash', 'strata-swift-1-5-iq3-s'], kept: [{ model: 'halo-e4b', code: 'shadowed' }], running: [] });
    expect(runtimeOf(rig.product(), 'halo-e4b')).toBe('strata');
  });

  it('fails with the list, and changes nothing, when no row can move', async () => {
    const { product } = await owner(3);
    const rig = hostOf(product, { shadowed: ['halo-e4b', 'borealis-27b', 'ember-flash', 'strata-swift-1-5-iq3-s'] });
    playMoveModels(rig.host, { action: 'move_models', from: 'strata', to: 'strata-0.9.2' });
    const job = rig.jobs[0];
    expect(job?.status).toBe('failed');
    expect(job?.outcome.result).toEqual({
      error_code: 'models_kept',
      from: 'strata',
      to: 'strata-0.9.2',
      kept: [
        { model: 'borealis-27b', code: 'shadowed' },
        { model: 'ember-flash', code: 'shadowed' },
        { model: 'halo-e4b', code: 'shadowed' },
        { model: 'strata-swift-1-5-iq3-s', code: 'shadowed' },
      ],
    });
    expect(job?.outcome.error).toBe(
      'no model of runtime `strata` could move to `strata-0.9.2`: borealis-27b (your own catalog defines it), ember-flash (your own catalog defines it), halo-e4b (your own catalog defines it), strata-swift-1-5-iq3-s (your own catalog defines it); nothing was changed',
    );
    expect(rig.product()).toBe(product);
    expect(rig.shown).toEqual([]);
  });

  it('keeps the rows a kind cannot read, as the service does', async () => {
    const { product } = await owner(3);
    // Models of the llama.cpp builds are GGUF files, which Strata’s pack is not.
    const rig = hostOf(product);
    playMoveModels(rig.host, { action: 'move_models', from: 'llama-cpp', to: 'strata-0.9.2' });
    expect(rig.jobs[0]?.status).toBe('failed');
    expect(rig.jobs[0]?.outcome.result).toMatchObject({ error_code: 'models_kept' });
    expect(JSON.stringify(rig.jobs[0]?.outcome.result)).toContain('{"model":"aster-35b-a3b","code":"cannot_read"}');
  });

  it('refuses whole a target it does not know, a move onto itself and a runtime nothing runs on', async () => {
    const { product } = await owner(3);
    const rig = hostOf(product);
    playMoveModels(rig.host, { action: 'move_models', from: 'strata', to: 'nope' });
    playMoveModels(rig.host, { action: 'move_models', from: 'strata', to: 'strata' });
    playMoveModels(rig.host, { action: 'move_models', from: 'strata-0.9.2', to: 'strata' });
    expect(rig.jobs.map((job) => job.status)).toEqual(['failed', 'failed', 'failed']);
    expect(rig.jobs.map((job) => job.outcome.error)).toEqual([
      'runtime `nope` is not registered',
      'runtime `strata` is where those models run already; nothing was changed',
      'no model runs on runtime `strata-0.9.2`; nothing was changed',
    ]);
    expect(rig.jobs.map((job) => job.outcome.result)).toEqual([undefined, { error_code: 'same_runtime' }, { error_code: 'no_models' }]);
    expect(rig.product()).toBe(product);
  });

  it('is not an action it plays when it is another', async () => {
    const { product } = await owner(3);
    const rig = hostOf(product);
    expect(playMoveModels(rig.host, { action: 'refresh' })).toBeNull();
    expect(rig.jobs).toEqual([]);
  });
});
