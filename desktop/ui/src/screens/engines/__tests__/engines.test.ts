import { describe, expect, it } from 'vitest';

import { EngineFactsSchema } from '../../../api/engines';
import { engineFacts, installPlan, withPlatform } from '../../../api/fixtureEngines';
import { loadScenario } from '../../../api/fixtureData';
import type { ScenarioName } from '../../../api/fixtureOptions';
import type { Dashboard, ProductSnapshot } from '../../../api/types';
import { createI18n } from '../../../i18n';
import { overview, percentOf, runningInstall, type Build, type Missing, type Overview, type Row } from '../model';
import { isGuided, menuOf, primaryOf, repairByReinstall } from '../rowActions';
import { sourceOf } from '../plan';
import { buildName, causeWords, dayText, gapLine, gapReason } from '../words';

async function scene(name: ScenarioName, platform: 'linux' | 'windows' = 'linux', offers = false, legacyWsl = false) {
  const scenario = await loadScenario(name);
  const product: ProductSnapshot = withPlatform(scenario.product, platform, legacyWsl);
  const dashboard: Dashboard | null = scenario.dashboard;
  const facts = engineFacts(product, platform, offers);
  return { product, dashboard, facts, view: overview({ product, dashboard, facts }) };
}

function rows(view: Overview): Row[] {
  return view.families.flatMap((family) => family.rows);
}

function build(view: Overview, id: string): Build {
  const found = rows(view).find((row) => row.kind === 'build' && row.runtime.id === id);
  if (found?.kind !== 'build') throw new Error(`no build ${id}`);
  return found;
}

function missing(view: Overview, backend: string): Missing {
  const found = rows(view).find((row) => row.kind === 'missing' && row.backend === backend);
  if (found?.kind !== 'missing') throw new Error(`no missing ${backend}`);
  return found;
}

describe('pinned_version_is_the_default_and_newer_is_opt_in', () => {
  it('shows no update while the offers are off, and an untested one as an offer when they are on', async () => {
    const off = await scene('ready');
    expect(off.view.offersEnabled).toBe(false);
    expect(build(off.view, 'llama-cpp-b12977').update).toBeNull();
    expect(off.view.updates).toBe(0);

    const on = await scene('ready', 'linux', true);
    const update = build(on.view, 'llama-cpp-b12977').update;
    expect(update?.kind).toBe('offer');
    expect(update?.version).toBe('b6912');
    expect(on.view.updates).toBe(1);
  });

  it('never offers anything over a build that is adopted or has no recipe', async () => {
    const { view } = await scene('ready', 'linux', true);
    expect(build(view, 'llama-cpp-mtp-fix').update).toBeNull();
    expect(build(view, 'ninfer-0.7.0').update).toBeNull();
    expect(build(view, 'llama-cpp-tq-0.3.1').update).toBeNull();
  });

  it('puts the pinned version before an offer when the installed one is not the pinned one', async () => {
    const { product, dashboard, facts } = await scene('ready', 'linux', true);
    const older = {
      ...product,
      runtimes: product.runtimes.map((runtime) => (runtime.id === 'llama-cpp-b12977' ? { ...runtime, version: 'b6700' } : runtime)),
    };
    const view = overview({ product: older, dashboard, facts });
    expect(build(view, 'llama-cpp-b12977').update).toEqual({ kind: 'pinned', version: 'b12977' });
  });
});

describe('untested_build_is_labelled_in_words_not_only_colour', () => {
  it('reads an untested build as untested, and the others as tested', async () => {
    const { view } = await scene('ready');
    expect(build(view, 'llama-cpp-mtp-fix').verification).toBe('untested');
    expect(build(view, 'llama-cpp-b12977').verification).toBe('tested');
    expect(primaryOf(build(view, 'llama-cpp-mtp-fix'), 'linux', false)).toEqual({ kind: 'test', reason: 'engines.reason.test' });
  });
});

describe('what the screen can say without facts', () => {
  it('reads the builds from the snapshot, says nothing of how far they are tested and offers nothing', async () => {
    const { product, dashboard } = await scene('ready');
    const view = overview({ product, dashboard, facts: null });
    expect(view.hasFacts).toBe(false);
    expect(rows(view).filter((row): row is Build => row.kind === 'build').every((row) => row.verification === 'unknown')).toBe(true);
    expect(view.updates).toBe(0);
    expect(view.offersEnabled).toBe(false);
    expect(missing(view, 'vllm').pinned).toBeNull();
  });

  it('finds a build whose program a model could not find, from the dashboard alone', async () => {
    const { product, dashboard } = await scene('ready');
    if (dashboard === null) throw new Error('no dashboard');
    const lost: Dashboard = {
      ...dashboard,
      models: {
        ...dashboard.models,
        models: dashboard.models.models.map((row) =>
          row.key === 'aster-35b-a3b' ? { ...row, backend_executable: false, backend_program: '/opt/engines/server' } : row,
        ),
      },
    };
    const view = overview({ product, dashboard: lost, facts: null });
    const broken = build(view, 'llama-cpp-b12977');
    expect(broken.status).toBe('broken');
    expect(broken.health).toMatchObject({ state: 'broken', code: 'program_missing', subject: '/opt/engines/server' });
    expect(view.needRepair).toBe(1);
  });

  it('does not take an engine that was never set up for one that lost its program', async () => {
    const { view } = await scene('ready');
    expect(missing(view, 'vllm').waiting).toBe(2);
    // The NInfer build whose requirement the daemon names, and the UI8 fixture build whose program
    // is gone; the vLLM that was never set up is not among them.
    expect(view.needRepair).toBe(2);
  });
});

describe('the groups and their rows', () => {
  it('gives Strata and PolyStrata separate groups', async () => {
    const { view } = await scene('ready');
    expect(view.families.map((family) => family.def.id)).toEqual(['llama', 'strata', 'polystrata', 'edge0', 'basalt', 'ninfer', 'vllm', 'freetoken']);
    const strata = view.families.find((family) => family.def.id === 'strata');
    expect(strata?.rows.map((row) => (row.kind === 'build' ? row.runtime.backend : row.backend))).toEqual(['strata']);
    const polystrata = view.families.find((family) => family.def.id === 'polystrata');
    expect(polystrata?.rows.map((row) => [row.kind, row.kind === 'build' ? row.runtime.backend : row.backend])).toEqual([
      ['build', 'polystrata'],
      ['missing', 'polystrata'],
    ]);
  });

  it('counts the models of a build, and marks the ones that run', async () => {
    const { view } = await scene('ready');
    expect(build(view, 'llama-cpp-b12977').models).toBe(3);
    expect(build(view, 'strata-0.1.57').status).toBe('running');
    expect(build(view, 'llama-cpp-b12977').status).toBe('idle');
    expect(build(view, 'freetoken-0.4.1').status).toBe('running');
    expect(build(view, 'llama-cpp-tq-0.3.1').status).toBe('idle');
    // UI8 adds two llama.cpp builds to the fixture: the configured fork (ready) and one whose
    // program is gone (broken, not counted here).
    expect(view.ready).toBe(8);
    expect(view.missing).toEqual(['edge0', 'basalt', 'vllm']);
  });
});

describe('guided_manual_steps_only_on_windows', () => {
  it('has a guided route for vLLM on Windows and an installer on Linux', async () => {
    const windows = await scene('ready', 'windows', false, true);
    const vllmWindows = missing(windows.view, 'vllm');
    expect(windows.view.system).toBe('windows');
    expect(vllmWindows.installable).toBe(false);
    expect(isGuided(vllmWindows, windows.view.system)).toBe(true);
    expect(vllmWindows.guided?.steps.map((step) => step.done)).toEqual([true, true, false, false]);
    expect(primaryOf(vllmWindows, 'windows', false)).toEqual({ kind: 'setUp', reason: null });

    const linux = await scene('ready', 'linux');
    const vllmLinux = missing(linux.view, 'vllm');
    expect(vllmLinux.installable).toBe(true);
    expect(vllmLinux.guided).toBeNull();
    expect(isGuided(vllmLinux, linux.view.system)).toBe(false);
    expect(primaryOf(vllmLinux, 'linux', false)).toEqual({ kind: 'install', reason: null });
  });

  it('offers an install for the three engines Linux builds from source', async () => {
    const empty = await scene('empty');
    for (const backend of ['edge0', 'polystrata', 'ninfer']) {
      const row = missing(empty.view, backend);
      expect(row.installable, backend).toBe(true);
      expect(primaryOf(row, 'linux', false), backend).toEqual({ kind: 'install', reason: null });
    }
  });

  it('offers an install for Basalt too, whose Linux plan comes from a pinned archive rather than a build', async () => {
    const empty = await scene('empty');
    const row = missing(empty.view, 'basalt');
    expect(row.installable).toBe(true);
    expect(primaryOf(row, 'linux', false)).toEqual({ kind: 'install', reason: null });
  });

  it('offers adoption, not an install, for an engine that has no recipe on the system', async () => {
    const empty = await scene('empty');
    const product = { ...empty.product, support: empty.product.support.map((entry) => (entry.backend === 'ninfer' ? { ...entry, install_available: false } : entry)) };
    const view = overview({ product, dashboard: empty.dashboard, facts: empty.facts });
    expect(missing(view, 'ninfer').installable).toBe(false);
    expect(primaryOf(missing(view, 'ninfer'), 'linux', false)).toEqual({ kind: 'adopt', reason: null });
  });
});

describe('no_speed_reporting_reason_is_shown_for_vllm', () => {
  it('reads what each kind declares from the product snapshot, whether it runs or not, with or without facts', async () => {
    const { product, dashboard, facts, view } = await scene('notel');
    expect(build(view, 'vllm-0.34.0').telemetry).toMatchObject({ state: 'gap', code: 'not_read' });
    expect(build(view, 'llama-cpp-b12977').telemetry).toEqual({ state: 'reported' });

    const bare = overview({ product, dashboard, facts: null });
    expect(build(bare, 'vllm-0.34.0').telemetry).toMatchObject({ state: 'gap', code: 'not_read' });
    expect(build(bare, 'llama-cpp-b12977').telemetry).toEqual({ state: 'reported' });
    expect(facts.backends.every((entry) => !('request_telemetry' in entry))).toBe(true);

    // vLLM reports no speed whether or not a model of it is loaded, or any build of it is there: the declaration is the kind's.
    expect(missing((await scene('ready')).view, 'vllm').telemetry).toMatchObject({ state: 'gap', code: 'not_read' });
    expect(missing((await scene('empty')).view, 'llama-cpp').telemetry).toEqual({ state: 'reported' });
  });

  it('says nothing of a kind the shell does not state, except what the status says of the engine that runs', async () => {
    const { product, dashboard } = await scene('notel');
    const unsaid: ProductSnapshot = { ...product, support: product.support.map((entry) => ({ ...entry, request_telemetry: null })) };
    const view = overview({ product: unsaid, dashboard, facts: null });
    expect(build(view, 'vllm-0.34.0').telemetry).toMatchObject({ state: 'gap', code: 'not_read' });
    expect(build(view, 'llama-cpp-b12977').telemetry).toEqual({ state: 'unknown' });
  });

  it('says it in the catalog words of both languages, and falls back to the daemon for a code it does not know', () => {
    const en = createI18n('en');
    const de = createI18n('de');
    const known = { state: 'gap', code: 'not_read', reason: 'daemon words' } as const;
    expect(gapLine(known, en)).toBe('Reports no speed; the gateway counts requests');
    expect(gapLine(known, de)).toBe('Meldet kein Tempo; nur die Anfragen werden gezählt');
    expect(gapReason(known, en)).toMatch(/does not read this engine's request figures/);
    expect(gapReason(known, de)).toMatch(/liest die Anfragezahlen/);
    const unknown = { state: 'gap', code: 'newer_word', reason: 'Words of a newer daemon.' } as const;
    expect(gapReason(unknown, de)).toBe('Words of a newer daemon.');
    expect(gapLine(unknown, de)).toBe('Meldet kein Tempo');
  });
});

describe('the actions of a row', () => {
  it('holds back what has nothing behind it, with its reason, and offers repair where it can be done', async () => {
    const { view } = await scene('ready');
    const gsq = build(view, 'ninfer-0.7.0-gsq');
    expect(primaryOf(gsq, 'linux', false)).toEqual({ kind: 'repair', reason: null });
    expect(repairByReinstall(gsq)).toBe(false); // adopted, and the cause is a missing requirement
    expect(primaryOf(build(view, 'llama-cpp-b12977'), 'linux', true)).toEqual({ kind: 'cancel', reason: null });
    expect(primaryOf(build(view, 'ninfer-0.7.0'), 'linux', false)).toBeNull();
  });

  it('allows a roll back only for a managed build with an earlier version, and a removal only when no model uses it', async () => {
    const { view } = await scene('ready');
    expect(menuOf(build(view, 'llama-cpp-b12977'))).toEqual({ rollback: 'ready', managed: true, inUseBy: 3, configured: false });
    expect(menuOf(build(view, 'llama-cpp-tq-0.3.1'))).toEqual({ rollback: 'none', managed: true, inUseBy: 0, configured: false });
    expect(menuOf(build(view, 'llama-cpp-mtp-fix'))).toEqual({ rollback: 'adopted', managed: false, inUseBy: 0, configured: false });
  });
});

describe('install jobs', () => {
  const job = (label: string, status: 'running' | 'succeeded', progress: number | null) => ({
    id: 'j',
    label,
    stage: 'downloading' as const,
    status,
    progress,
    downloaded_bytes: 50,
    total_bytes: 200,
    message: '',
    log_path: '',
    error: null,
    result: null,
    setup: null,
  });

  it('finds the running install of an engine by what the job says of itself', () => {
    expect(runningInstall([job('Install vLLM', 'running', 0.3)], ['vLLM'])?.id).toBe('j');
    expect(runningInstall([job('Install vLLM', 'succeeded', 1)], ['vLLM'])).toBeNull();
    expect(runningInstall([job('Install llama.cpp', 'running', 0.3)], ['vLLM'])).toBeNull();
  });

  it('reads the percent from the progress, else from the bytes', () => {
    expect(percentOf(job('x', 'running', 0.382))).toBe(38);
    expect(percentOf(job('x', 'running', null))).toBe(25);
  });
});

describe('the words of a build', () => {
  const en = createI18n('en');
  const runtime = (label: string, version: string) => ({ id: 'r', backend: 'llama-cpp', label, version, program: '/p', runtime_dir: null, ownership: 'managed' as const, source: null, integrity: null, previous: [] });

  it('leaves the engine and the version out of the name, and names the main line when nothing is left', () => {
    expect(buildName(runtime('llama.cpp cpu (b11960)', 'b11960'), 'llama.cpp', en)).toBe('cpu');
    expect(buildName(runtime('upstream', 'b11960'), 'llama.cpp', en)).toBe('upstream');
    expect(buildName(runtime('llama.cpp', 'b11960'), 'llama.cpp', en)).toBe('llama.cpp');
    expect(buildName(runtime('PolyStrata', '0.9.2'), 'Strata', en)).toBe('PolyStrata');
    // An install's label leaves only its build in brackets: the family's name stands before it (rc16).
    expect(buildName(runtime('Strata 0.1.57 (cuda13)', '0.1.57'), 'Strata', en)).toBe('Strata (cuda13)');
    expect(buildName(runtime('Own build', 'mtp-fix'), 'llama.cpp', en)).toBe('Own build');
  });

  it('names a Python engine the way the others are named, not by a note in brackets', () => {
    // the label the product registers for a managed Python environment: the engine and its version
    expect(buildName(runtime('FreeToken 0.1.3', '0.1.3'), 'FreeToken', en)).toBe('upstream');
    expect(buildName(runtime('vLLM 0.29.0', '0.29.0'), 'vLLM', en)).toBe('upstream');
  });

  it('says why a build is broken in both languages, and shows the daemon sentence for a word it does not know', () => {
    const de = createI18n('de');
    const needs = { state: 'broken', code: 'requirement_missing', subject: 'CUDA toolkit 13.0', detail: '' } as const;
    expect(causeWords(needs, en)).toBe('CUDA toolkit 13.0 is missing');
    expect(causeWords(needs, de)).toBe('CUDA toolkit 13.0 fehlt');
    expect(causeWords({ state: 'broken', code: 'odd', subject: '', detail: 'It broke.' }, de)).toBe('It broke.');
  });

  it('writes a day without the year in the language of the window', () => {
    const day = Date.UTC(2026, 9, 24, 12);
    expect(dayText(day, 'en-US')).toBe('Oct 24');
    expect(dayText(day, 'de-DE')).toBe('24. Okt.');
  });
});

describe('the facts and the plans', () => {
  it('parses what the fixture says as engine facts, and reads a word it does not know as unknown', async () => {
    const { facts } = await scene('ready', 'windows', true);
    expect(EngineFactsSchema.parse(facts)).toEqual(facts);
    const odd = EngineFactsSchema.parse({ builds: [{ runtime_id: 'a', verification: 'new-word' }], backends: [] });
    expect(odd.builds[0]?.verification).toBe('unknown');
    expect(odd.offers_enabled).toBe(false);
  });

  it('reads where an install comes from', () => {
    const archive = installPlan('a', 'llama-cpp', 'llama.cpp', 'b1', 'linux');
    expect(sourceOf(archive)).toEqual({ kind: 'download', host: 'downloads.example.org' });
    const python = installPlan('v', 'vllm', 'vLLM', '0.29.0', 'linux');
    expect(sourceOf(python)).toEqual({ kind: 'python', packages: ['vllm==0.29.0'] });
  });
});
