import { describe, expect, it } from 'vitest';

import type { InstallPlan, JobSnapshot } from '../../../api';
import { archivesScript, strataPlan, strataRefusal } from '../../../api/fixtureStrataInstall';
import { createI18n } from '../../../i18n';
import { faultOf } from '../faults';
import { runningInstall } from '../model';
import { overallOf, partSizes } from '../parts';
import { archivesOf, sourceOf } from '../plan';

// Strata's install is two archives of one release. The plan names both, the dialog shows their sum and
// the host they come from, and the job of the daemon reports each download on its own: the window adds
// the sizes up so that the bar fills once. The plan here is the fixture's, which copies the pins of
// `src/product/recipes/strata.rs`.

const CONTROL = 100_087_576;
const CUDA13 = 723_498_702;
const CUDA12 = 949_797_317;

const plan = (pc: 'cuda13' | 'cuda12' = 'cuda13'): InstallPlan => strataPlan('strata-0.9.2', '0.9.2', pc);

const idle: JobSnapshot = {
  id: 'j1',
  label: 'Install Strata 0.9.2 (cuda13)',
  stage: 'queued',
  status: 'running',
  progress: null,
  downloaded_bytes: 0,
  total_bytes: null,
  message: '',
  log_path: '',
  error: null,
  result: null,
  setup: null,
};

describe('the plan of Strata', () => {
  it('is the sum of its two archives, for the engine the PC runs', () => {
    expect(plan().known_download_bytes).toBe(CONTROL + CUDA13);
    expect(plan('cuda12').known_download_bytes).toBe(CONTROL + CUDA12);
    expect(partSizes(plan())).toEqual([CONTROL, CUDA13]);
  });

  it('contacts the host the archives are on, once', () => {
    expect(sourceOf(plan())).toEqual({ kind: 'download', host: 'github.com' });
    expect(archivesOf(plan()).map((part) => part.bytes)).toEqual([CONTROL, CUDA13]);
  });

  it('names every host when the archives are on several', () => {
    const odd: InstallPlan = { ...plan(), source: { kind: 'archives', parts: [{ url: 'https://one.example/a.tar.gz', bytes: 1 }, { url: 'https://two.example/b.tar.gz', bytes: 2 }, { url: 'https://one.example/c.tar.gz', bytes: 3 }] } };
    expect(sourceOf(odd)).toEqual({ kind: 'download', host: 'one.example, two.example' });
  });

  it('has no sizes to add up for a plan of one archive, or of archives that state none', () => {
    expect(partSizes({ ...plan(), source: { kind: 'archive', url: 'https://one.example/a.tar.gz' } })).toEqual([]);
    expect(partSizes({ ...plan(), source: { kind: 'archives', parts: [{ url: 'https://one.example/a', bytes: 1 }, { url: 'https://one.example/b' }] } })).toEqual([]);
    expect(sourceOf({ ...plan(), source: { kind: 'archives', parts: [] } })).toEqual({ kind: 'unknown' });
  });
});

describe('how far an install of two archives has got', () => {
  const sizes = partSizes(plan());
  const total = CONTROL + CUDA13;

  /** The job after each step of the daemon's script, with the figures the daemon leaves on it. */
  function steps(): readonly JobSnapshot[] {
    const script = archivesScript(plan()) ?? [];
    let job = idle;
    return script.map((patch) => {
      job = { ...job, ...patch };
      return job;
    });
  }

  it('is one figure over both downloads: never back, never full before the install is', () => {
    let last = 0;
    for (const job of steps()) {
      // Before the first byte the job names no archive and no total; the window shows it as it is.
      if (job.total_bytes === null) continue;
      const shown = overallOf(job, sizes);
      expect(shown.total_bytes).toBe(total);
      expect(shown.downloaded_bytes).toBeGreaterThanOrEqual(last);
      expect(shown.progress ?? 0).toBeLessThan(1);
      last = shown.downloaded_bytes;
    }
    expect(last).toBe(total);
  });

  it('adds the finished archive to the one that downloads', () => {
    const second = steps().find((job) => job.stage === 'downloading' && job.total_bytes === CUDA13 && job.downloaded_bytes > 0);
    expect(second).toBeDefined();
    const shown = overallOf(second ?? idle, sizes);
    expect(shown.downloaded_bytes).toBe(CONTROL + (second?.downloaded_bytes ?? 0));
  });

  it('is about half after three of the seven steps of the large archive', () => {
    const third = steps().filter((job) => job.stage === 'downloading' && job.total_bytes === CUDA13 && job.downloaded_bytes > 0)[2];
    const fraction = overallOf(third ?? idle, sizes).progress ?? 0;
    expect(fraction).toBeGreaterThan(0.45);
    expect(fraction).toBeLessThan(0.56);
  });

  it('keeps the first archive whole through its checksum and unpacking, and the whole through the checks', () => {
    const [first] = steps().filter((job) => job.stage === 'verifying');
    expect(overallOf(first ?? idle, sizes).downloaded_bytes).toBe(CONTROL);
    const checks = steps().find((job) => job.stage === 'validating');
    expect(overallOf(checks ?? idle, sizes).downloaded_bytes).toBe(total);
  });

  it('leaves a job as it is when it cannot say which archive it is in', () => {
    expect(overallOf(idle, sizes)).toBe(idle);
    const unknown = { ...idle, total_bytes: 5, downloaded_bytes: 2 };
    expect(overallOf(unknown, sizes)).toBe(unknown);
    const one = { ...idle, total_bytes: CONTROL };
    expect(overallOf(one, [CONTROL])).toBe(one);
  });
});

describe('a PC Strata cannot be installed on', () => {
  const english = createI18n('en');
  const german = createI18n('de');
  const job = (pc: 'driver_old' | 'card_old' | 'no_card' | 'unknown'): JobSnapshot => ({ ...idle, status: 'failed', error: strataRefusal('strata', pc)?.words ?? '', result: strataRefusal('strata', pc)?.result ?? null });

  it('is refused only for Strata, and only on those PCs', () => {
    expect(strataRefusal('strata', 'cuda13')).toBeNull();
    expect(strataRefusal('strata', 'cuda12')).toBeNull();
    expect(strataRefusal('strata', undefined)).toBeNull();
    expect(strataRefusal('llama-cpp', 'driver_old')).toBeNull();
  });

  it('names the driver it found and the one it needs', () => {
    const fault = faultOf(job('driver_old'));
    expect(fault?.values).toEqual({ found: '570.86', wanted: '575.51' });
    expect(english.dynamic(fault?.key ?? 'engines.fault.installer_failed', fault?.values)).toContain('570.86');
    expect(english.dynamic(fault?.key ?? 'engines.fault.installer_failed', fault?.values)).toContain('575.51 or newer');
    expect(german.dynamic(fault?.key ?? 'engines.fault.installer_failed', fault?.values)).toContain('575.51 oder neuer');
  });

  it('names the capability of a card that is too old, and says nothing of "you"', () => {
    const fault = faultOf(job('card_old'));
    expect(fault?.code).toBe('strata_card_old');
    expect(english.dynamic(fault?.key ?? 'engines.fault.installer_failed', fault?.values)).toContain('compute capability is 5.2');
    const words = german.dynamic(fault?.key ?? 'engines.fault.installer_failed', fault?.values);
    expect(words).toContain('5.2');
    expect(words).not.toMatch(/\b(Ihre|Ihr|Sie|du|dein)\b/);
  });

  it('has words for the PC with no card and the one whose driver says nothing', () => {
    expect(faultOf(job('no_card'))?.code).toBe('strata_no_card');
    expect(faultOf(job('unknown'))?.code).toBe('strata_figures_unknown');
  });
});

describe('an install that was started before the page was opened', () => {
  const running = (label: string): JobSnapshot => ({ ...idle, label });

  it('is found by the engine’s name, with or without the version and the build the plan names', () => {
    expect(runningInstall([running('Install Strata')], ['Strata'])?.id).toBe('j1');
    expect(runningInstall([running('Install Strata 0.1.57 (cuda13)')], ['Strata'])?.id).toBe('j1');
  });

  it('is not the install of another engine whose name begins the same', () => {
    expect(runningInstall([running('Install StrataFoo 1.0')], ['Strata'])).toBeNull();
    expect(runningInstall([running('Install PolyStrata 0.9.2')], ['Strata'])).toBeNull();
  });
});
