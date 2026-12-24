// Check the engine catalogs and release pickers against Hub metadata without fetching model weights.
// With `--sizes` the download sizes "Add a model" shows (`catalogSizes.json`) are written from the same listings.
import { readFileSync, writeFileSync } from 'node:fs';
import { z } from 'zod';
import { backendCatalog } from '../src/screens/engines/backendCatalog.ts';
import { RELEASE_GROUPS } from '../src/screens/huggingface/releaseModels.ts';
import { VLLM_RELEASES } from '../src/screens/models/vllmReleases.ts';

const Listing = z.object({
  sha: z.string(),
  cardData: z.object({ license: z.string().min(1), license_name: z.string().optional() }),
  siblings: z.array(z.object({
    rfilename: z.string(),
    lfs: z.object({ sha256: z.string().regex(/^[a-f0-9]{64}$/u), size: z.number().positive() }).optional(),
  })),
});

const strataPins = new Set(readFileSync(new URL('../../../assets/strata-inkling-models.txt', import.meta.url), 'utf8').trim().split(/\r?\n/u));
const backends = new Set([...RELEASE_GROUPS.map((group) => group.backend), 'edge0', 'vllm']);
const entries = [...backends].flatMap((backend) => ['linux', 'windows'].flatMap((os) =>
  backendCatalog(backend, os).map((entry) => ({ ...entry.target, backend, reference: entry.route === 'vllm', folder: entry.route === 'folder' }))));
const models = entries.filter((entry) => !entry.reference);
const references = new Set([...VLLM_RELEASES.map((release) => release.value), ...entries.filter((entry) => entry.reference).map((entry) => entry.repo)]);
const repositories = new Set([...models.map((model) => model.repo), ...references]);

function checkShards(first: string, files: z.output<typeof Listing>['siblings']): void {
  const suffix = /-00001-of-(\d{5})(\.(?:gguf|safetensors))$/iu;
  const match = suffix.exec(first);
  if (!match) return;
  for (let part = 2; part <= Number(match[1]); part++) {
    const name = first.replace(suffix, '-' + String(part).padStart(5, '0') + '-of-$1$2');
    if (!files.some((file) => file.rfilename === name && file.lfs)) throw new Error('missing shard or digest: ' + name);
  }
}

type Files = z.output<typeof Listing>['siblings'];

/** The bytes of a file with its other parts, of a model folder, or of a reference's weights. */
function bytesOf(model: { readonly file: string; readonly reference: boolean; readonly folder: boolean }, files: Files): number {
  const stem = model.file.replace(/-00001-of-(\d{5})(\.\w+)$/u, '');
  const total = /-00001-of-(\d{5}\.\w+)$/u.exec(model.file)?.[1];
  const wanted = files.filter(({ rfilename: name }) =>
    model.folder || (model.reference ? name.endsWith('.safetensors') && !name.includes('/')
      : total === undefined ? name === model.file : name.startsWith(stem + '-') && name.endsWith('-of-' + total)));
  return wanted.reduce((sum, file) => sum + (file.lfs?.size ?? 0), 0);
}

const sizes = new Map<string, number>();

for (const repo of repositories) {
  try {
    const response = await fetch('https://huggingface.co/api/models/' + repo + '?blobs=true', { signal: AbortSignal.timeout(30_000) });
    if (!response.ok) throw new Error('HTTP ' + String(response.status));
    const listing = Listing.parse(await response.json());
    // The IB download route needs a named licence. vLLM resolves model references itself,
    // and some publishers record their terms in a repository licence file.
    const termsFile = references.has(repo) && listing.siblings.some((file) => /^licen[cs]e(?:\.md|\.txt)?$/iu.test(file.rfilename));
    if (listing.cardData.license === 'other' && !listing.cardData.license_name?.trim() && !termsFile) {
      throw new Error('missing licence details');
    }
    for (const model of models.filter((choice) => choice.repo === repo)) {
      const asset = listing.siblings.find((file) => file.rfilename === model.file)?.lfs;
      if (asset === undefined) {
        throw new Error('missing file, size or SHA-256: ' + model.file);
      }
      checkShards(model.file, listing.siblings);
      if (model.backend === 'strata' && model.file.startsWith('Inkling-2-Mini-') && !strataPins.has([model.file, asset.size, asset.sha256].join(' '))) {
        throw new Error('the published file differs from the Inkling engine pin: ' + model.file);
      }
    }
    if (references.has(repo) && (!listing.siblings.some((file) => file.rfilename === 'config.json')
      || !listing.siblings.some((file) => file.rfilename.endsWith('.safetensors') && file.lfs !== undefined))) {
      throw new Error('missing configuration or safetensors weights');
    }
    for (const entry of entries.filter((choice) => choice.repo === repo)) sizes.set(repo + '/' + entry.file, bytesOf(entry, listing.siblings));
    console.log(repo, listing.sha);
  } catch (error) {
    console.error(repo, error instanceof Error ? error.message : String(error));
    process.exitCode = 1;
  }
}

if (process.argv.includes('--sizes') && process.exitCode === undefined) {
  const sorted = [...sizes].filter(([, bytes]) => bytes > 0).sort(([left], [right]) => (left < right ? -1 : 1));
  writeFileSync(new URL('../src/screens/huggingface/catalogSizes.json', import.meta.url), JSON.stringify(Object.fromEntries(sorted), null, 2) + '\n');
}
