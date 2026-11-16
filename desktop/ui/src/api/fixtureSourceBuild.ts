// The engines a Linux PC builds from pinned source (Edge0, PolyStrata, NInfer), as the fixture build plays
// them: the support entry that now offers an install, the plan of `kind: "source_build"` the recipes make
// (src/product/recipes/linux_source.rs), and the job of an install, which downloads the parts, builds on
// the PC and checks the result. FIXTURE-ONLY: nothing here is in the production bundle (the dist audit
// finds no trace of it); the sizes are the pinned ones, the digests are not.
import { en } from '../i18n/en';
import type { PlanFact } from './engines';
import type { InstallPlan, JobSnapshot, ProductSnapshot } from './types';

type Support = ProductSnapshot['support'][number];

/** The engines a Linux PC builds from source. */
export const SOURCE_BUILT = ['edge0', 'polystrata', 'ninfer'] as const;

export function isSourceBuilt(backend: string): backend is (typeof SOURCE_BUILT)[number] {
  return SOURCE_BUILT.some((candidate) => candidate === backend);
}

/**
 * The support entry of such an engine on Linux, as `support_matrix_for(Linux)` makes it once the product builds
 * them: installable, with what the card and the tools must be and what the person is told before the build.
 */
export function linuxSourceSupport(entry: Support): Support {
  if (!isSourceBuilt(entry.backend)) return entry;
  const note = en.engines.note;
  const ninfer = entry.backend === 'ninfer';
  return {
    ...entry,
    install_available: true,
    requirements: [ninfer ? note.ninferLinuxRequirement : note.linuxRtxCuda13, ninfer ? note.ninferLinuxTools : note.linuxBuildTools],
    limitations: [note.untested, ...(entry.backend === 'edge0' ? [note.edge0LinuxRuntimeOnly] : []), ...(ninfer ? [note.ninferLinuxModel] : []), note.linuxBuiltHere],
  };
}

const NO_DIGEST = '0'.repeat(64);

function part(url: string, bytes: number, dest: string, include: string[] = []) {
  return { url, sha256: NO_DIGEST, bytes, format: 'tar_gz', dest, strip_components: 1, include };
}

const GGML = part('https://codeload.github.com/ggml-org/llama.cpp/tar.gz/3cf03257f219afbe7334045ff7c6a06ac68c627d', 37_513_049, '');
const CONTROL = { ...part('https://github.com/Niko1221/Strata/releases/download/v0.2.13/strata-control-0.1.59.1-linux-x86_64.tar.gz', 100_087_576, 'strata-python', ['python']), strip_components: 0 };

/** The compilers that produce wrong answers for the newest cards (nvcc 13.2.0 to 13.2.85). */
const REFUSED = { from: '13.2.0', below: '13.2.86' };

const NEEDS = { cmake: '3.24', cuda: '13.0', cuda_refused: REFUSED, libraries: [] };

const RECIPES = {
  edge0: {
    label: 'Edge0',
    parts: [
      part('https://codeload.github.com/Edge0-AI/Edge0/tar.gz/3203c39809586d6629280706dde6b9c59809ad29', 21_138_656, '', ['edge0-infer', 'edge0-strata', 'LICENSE', 'NOTICE']),
      { ...GGML, dest: 'edge0-strata/third_party/llama.cpp' },
      CONTROL,
    ],
    needs: NEEDS,
    steps: [
      { label: 'Configuring the engine', args: ['-S', '{work}/edge0-strata', '-B', '{work}/edge0-strata/build', '-G', 'Ninja'], seconds: 120 },
      { label: 'Building the engine', args: ['--build', '{work}/edge0-strata/build', '--target', 'strata'], seconds: 1800 },
      { label: 'Configuring edge0-infer', args: ['-S', '{work}/edge0-infer', '--preset', 'cpu'], seconds: 120 },
      { label: 'Building edge0-infer', args: ['--build', '{work}/edge0-infer/build/cpu', '--target', 'edge0-infer'], seconds: 1200 },
    ],
    outputs: [{ from: 'edge0-infer/build/cpu/bin/edge0-infer', to: 'edge0-infer' }],
    executable: 'edge0-infer',
    checks: [{ label: 'the engine', program: 'edge0-strata/build/strata', args: ['--version'] }],
  },
  polystrata: {
    label: 'PolyStrata',
    parts: [part('https://codeload.github.com/simplexai-labs/PolyStrata/tar.gz/83a7a33', 28_612_239, ''), { ...GGML, dest: 'third_party/llama.cpp' }, CONTROL],
    needs: NEEDS,
    steps: [
      { label: 'Configuring the engine', args: ['-S', '{work}', '-B', '{work}/build-poly', '-G', 'Ninja'], seconds: 120 },
      { label: 'Building the engine', args: ['--build', '{work}/build-poly', '--target', 'strata-poly'], seconds: 1800 },
    ],
    outputs: [{ from: 'build-poly/strata-poly', to: 'engine-poly/strata-poly' }],
    executable: 'python/bin/python3',
    checks: [{ label: 'the engine', program: 'python/bin/python3', args: ['-I', '-c', 'import serve.server'] }],
  },
  ninfer: {
    label: 'NInfer',
    parts: [part('https://codeload.github.com/Neroued/ninfer/tar.gz/64d10fbf9f8e6bfc79ab0570b94674c5b9997929', 11_275_102, '')],
    needs: {
      cmake: '3.28',
      cuda: '13.1',
      cuda_refused: REFUSED,
      libraries: ['hwloc', 'liburing', 'libavformat', 'libavcodec', 'libavutil', 'libswscale', 'libcurl'].map((module) => ({ module })),
    },
    steps: [
      { label: 'Configuring the engine', args: ['-S', '{work}', '-B', '{work}/build', '-G', 'Ninja'], seconds: 120 },
      { label: 'Building the engine', args: ['--build', '{work}/build', '--target', 'ninfer-serve'], seconds: 2400 },
    ],
    outputs: [{ from: 'build/apps/ninfer-serve', to: 'bin/ninfer-serve' }],
    executable: 'bin/ninfer-serve',
    checks: [{ label: 'the server', program: 'bin/ninfer-serve', args: ['--help'] }],
  },
} satisfies Record<(typeof SOURCE_BUILT)[number], object>;

/** The plan of `backend` on a Linux PC with a card the recipe serves: the parts to fetch, what the PC needs, the steps, what is kept. */
export function sourceBuildPlan(id: string, backend: (typeof SOURCE_BUILT)[number], version: string): PlanFact {
  const recipe = RECIPES[backend];
  return {
    id,
    backend,
    label: `${recipe.label} ${version}`,
    version,
    platform: 'linux',
    architecture: 'x86_64',
    source: {
      kind: 'source_build',
      parts: recipe.parts,
      needs: recipe.needs,
      steps: recipe.steps,
      outputs: recipe.outputs,
      executable: recipe.executable,
      required_files: [],
      checks: recipe.checks,
    },
    validation_args: [],
    known_download_bytes: recipe.parts.reduce((total, entry) => total + entry.bytes, 0),
    requirements: needsOf(backend === 'ninfer'),
    build: null,
    variant: null,
  };
}

/** The sentences a plan of such an engine carries under "Needs": the card and the tools. What the build does on this PC is a note of the engine, not a need. */
function needsOf(ninfer: boolean): string[] {
  const note = en.engines.note;
  return ninfer ? [note.ninferLinuxRequirement, note.ninferLinuxTools] : [note.linuxRtxCuda13, note.linuxBuildTools];
}

/** How many steps of the job the build takes: long enough to be seen, short enough for a test. */
const BUILD_TICKS = 8;

/** The sizes of the parts of a plan that builds, in order; `null` for any other plan. */
function sizesOf(plan: InstallPlan): readonly number[] | null {
  const { source } = plan;
  if (typeof source !== 'object' || source === null || Array.isArray(source) || source.kind !== 'source_build' || !Array.isArray(source.parts)) return null;
  return source.parts.flatMap((entry) => (typeof entry === 'object' && entry !== null && 'bytes' in entry && typeof entry.bytes === 'number' ? [entry.bytes] : []));
}

/**
 * What the job says at each step of an install that builds: each part comes down with its own fraction and byte
 * count (they begin at 0 again for the next one, as the daemon reports them), is checked and unpacked; then the
 * build runs with no bytes, no rate and no time left; the checks and the publishing come last. `null` for a plan
 * that does not build.
 */
export function sourceBuildScript(plan: InstallPlan): readonly Partial<JobSnapshot>[] | null {
  const sizes = sizesOf(plan);
  if (sizes === null) return null;
  const steps: Partial<JobSnapshot>[] = [];
  sizes.forEach((size, index) => {
    const turn = `${String(index + 1)} of ${String(sizes.length)}`;
    for (let at = 1; at <= 3; at += 1) {
      const downloaded = Math.round((size * at) / 3);
      steps.push({ stage: 'downloading', downloaded_bytes: downloaded, total_bytes: size, progress: downloaded / size, message: `Downloading source archive ${turn}` });
    }
    steps.push({ stage: 'verifying', message: `Checking release checksum ${turn}` });
    steps.push({ stage: 'extracting', message: `Extracting verified source ${turn}` });
  });
  for (let at = 0; at < BUILD_TICKS; at += 1) {
    steps.push({ stage: 'building', progress: null, downloaded_bytes: 0, total_bytes: null, message: 'Building the engine' });
  }
  steps.push({ stage: 'validating', message: 'Running the checks on the built runtime' });
  steps.push({ stage: 'publishing', message: 'Publishing the checked runtime' });
  return steps;
}
