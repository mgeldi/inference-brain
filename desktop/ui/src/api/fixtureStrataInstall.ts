// Strata's install in the fixture build: the plan the Linux recipe makes (`src/product/recipes/strata.rs`:
// the Control bundle and the engine of the PC's build, two archives from the upstream feed), the refusals it
// ends with for a PC it cannot serve, and the job of two archives, which reports each download on its
// own as the daemon does. FIXTURE-ONLY: nothing here is in the production bundle (the dist audit finds
// no trace of it), and every figure but the pinned sizes is synthetic.
//
// `?strata=cuda12` is a PC whose card needs the larger engine; `driver_old`, `card_old`, `no_card` and
// `unknown` are the PCs the recipe refuses, each with the words and the code the daemon gives
// (`RecipeError::fault_code`, `ProductError::job_result`). Without the query the PC gets `cuda13`.
import type { PlanFact } from './engines';
import type { InstallPlan, JobSnapshot } from './types';

export const STRATA_PCS = ['cuda13', 'cuda12', 'driver_old', 'card_old', 'no_card', 'unknown'] as const;
export type StrataPc = (typeof STRATA_PCS)[number];

/** The PC a page asks for (`?strata=`); an unknown word is the ordinary one. */
export function strataPcOf(search: string): StrataPc {
  const asked = new URLSearchParams(search).get('strata');
  return STRATA_PCS.find((candidate) => candidate === asked) ?? 'cuda13';
}

/** The size of the Control bundle and of each engine package of the v0.2.23 feed, as the recipe pins them. */
const CONTROL_BYTES = 94_828_716;
const ENGINE_BYTES = { cuda13: 593_430_761, cuda12: 782_729_076 } as const;

const RELEASE = 'https://github.com/Niko1221/Strata/releases/download';

/** The sentences of `src/product/recipes/notes.rs` that the plan of each engine carries. */
const NEEDS = {
  cuda13: ['An NVIDIA graphics card with driver 580.65 or newer.', 'About 1.2 GiB of disk space once installed, 1.7 GiB while it installs.'],
  cuda12: ['An NVIDIA graphics card with driver 575.51 or newer.', 'About 1.5 GiB of disk space once installed, 2.2 GiB while it installs.'],
} as const;
const SYSTEM = 'A reasonably recent Linux, such as Ubuntu 22.04 or newer. This is checked before anything is downloaded.';
const SELF_CONTAINED = 'Strata brings its own Python. No compiler, CUDA toolkit or administrator rights are needed, and no model is downloaded or started.';

const ADOPT_TAIL = 'existing installations can still be adopted';

/** What the recipe says of a PC it refuses: the daemon's words and the `result` of the failed job. */
interface Refusal {
  readonly words: string;
  readonly result: Readonly<Record<string, string>>;
}

const REFUSALS: Readonly<Record<Exclude<StrataPc, 'cuda13' | 'cuda12'>, Refusal>> = {
  no_card: {
    words: "Strata's engine runs on NVIDIA graphics cards, and none was found on this PC. You can adopt an existing Strata installation.",
    result: { error_code: 'strata_no_card' },
  },
  driver_old: {
    words: `NVIDIA driver 570.86 is older than 575.51, the oldest driver a Strata engine runs on; update the driver to 575.51 or newer; ${ADOPT_TAIL}`,
    result: { error_code: 'strata_driver_old', found: '570.86', wanted: '575.51' },
  },
  card_old: {
    words: `a card with compute capability 5.2 is older than any Strata engine is built for (compute capability 6.0 or newer); ${ADOPT_TAIL}`,
    result: { error_code: 'strata_card_old', found: '5.2' },
  },
  unknown: {
    words: `the NVIDIA driver version could not be read, so no Strata engine can be chosen for this card; ${ADOPT_TAIL}`,
    result: { error_code: 'strata_figures_unknown' },
  },
};

/** The refusal of `find_install_plan` for Strata on the PC `pc`, or `null` when the PC is served. */
export function strataRefusal(backend: string, pc: StrataPc | undefined): Refusal | null {
  if (backend !== 'strata' || pc === undefined || pc === 'cuda13' || pc === 'cuda12') return null;
  return REFUSALS[pc];
}

function part(name: string, bytes: number, dest: string, tag = 'v0.2.23') {
  return { url: `${RELEASE}/${tag}/${name}`, sha256: '0'.repeat(64), bytes, format: 'tar_gz', dest, strip_components: 0, include: [] };
}

/** The plan of Strata for a PC the recipe serves: two archives, the size of both, the sentences the recipe writes. */
export function strataPlan(id: string, version: string, pc: StrataPc | undefined, platform: 'linux' | 'windows' = 'linux'): PlanFact {
  const build = pc === 'cuda12' ? 'cuda12' : 'cuda13';
  const windows = platform === 'windows';
  const engine = windows ? { cuda12: 754_380_159, cuda13: 494_708_298 }[build] : ENGINE_BYTES[build];
  const control = windows ? 68_055_221 : CONTROL_BYTES;
  const python = windows ? 'python/python.exe' : 'python/bin/python3';
  const executable = windows ? 'engine/strata.exe' : 'engine/strata';
  const parts = [
    windows ? { ...part('strata-control-0.1.70-windows-x86_64.zip', control, ''), format: 'zip' } : part('strata-control-0.1.70-linux-x86_64.tar.gz', control, ''),
    part(`strata-engine-${windows ? '0.1.70' : '0.1.69'}-${platform}-x86_64-cuda-${build}.tar.gz`, engine, 'engine', windows ? 'v0.2.23' : 'v0.2.22'),
  ];
  const requirements = windows
    ? [build === 'cuda12' ? 'An NVIDIA graphics card with driver 576.02 or newer.' : NEEDS[build][0], SELF_CONTAINED]
    : [NEEDS[build][0], SYSTEM, NEEDS[build][1], SELF_CONTAINED];
  return {
    id,
    backend: 'strata',
    label: `Strata ${version} (${build})`,
    version,
    platform,
    architecture: 'x86_64',
    source: {
      kind: 'archives',
      parts,
      executable: python,
      required_files: ['serve/server.py', 'data/expert-profile.bin', executable, 'engine/BUILD.json'],
      checks: [
        { label: 'the bundled Python packages', program: python, args: ['-I', '-c', 'import numpy'] },
        { label: 'the engine', program: executable, args: ['--version'] },
      ],
      system_requirements: windows ? [] : [{ kind: 'glibcxx', minimum: '3.4.30' }],
    },
    validation_args: [],
    known_download_bytes: control + engine,
    requirements,
    build: null,
    variant: build,
  };
}

/** The sizes of the archives of a plan that has several, in order; `null` for any other plan. */
function sizesOf(plan: InstallPlan): readonly number[] | null {
  const { source } = plan;
  if (typeof source !== 'object' || source === null || Array.isArray(source) || source.kind !== 'archives' || !Array.isArray(source.parts)) return null;
  const sizes = source.parts.flatMap((entry) => (typeof entry === 'object' && entry !== null && 'bytes' in entry && typeof entry.bytes === 'number' ? [entry.bytes] : []));
  return sizes.length > 1 ? sizes : null;
}

/** How many steps the download of an archive takes; the second, the large one, takes seven, so that three of them are half the whole. */
const DOWNLOAD_STEPS = [2, 7] as const;

/** The size in the words of the daemon's own message. */
function megabytes(bytes: number): string {
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
}

/**
 * What the job says at each step of an install of several archives, as the daemon does: the words of the
 * archive's turn when it starts, then a fraction and a byte count of that archive alone while it downloads
 * (they begin at 0 again for the next one), then the checksum and the unpacking, which leave the finished
 * archive's figures on the job; after the last come the checks and the publishing. `null` for a plan of one.
 */
export function archivesScript(plan: InstallPlan): readonly Partial<JobSnapshot>[] | null {
  const sizes = sizesOf(plan);
  if (sizes === null) return null;
  const steps: Partial<JobSnapshot>[] = [];
  sizes.forEach((size, index) => {
    const turn = `${String(index + 1)} of ${String(sizes.length)}`;
    const count = DOWNLOAD_STEPS[index] ?? 4;
    steps.push({ stage: 'downloading', message: `Downloading runtime archive ${turn}` });
    for (let at = 1; at <= count; at += 1) {
      const downloaded = Math.round((size * at) / count);
      steps.push({ stage: 'downloading', downloaded_bytes: downloaded, total_bytes: size, progress: downloaded / size, message: `Downloaded ${megabytes(downloaded)}` });
    }
    steps.push({ stage: 'verifying', message: `Checking release checksum ${turn}` });
    steps.push({ stage: 'extracting', message: `Extracting verified runtime ${turn}` });
  });
  steps.push({ stage: 'validating', message: 'Running the checks on the unpacked runtime' });
  steps.push({ stage: 'publishing', message: 'Publishing the checked runtime' });
  return steps;
}
