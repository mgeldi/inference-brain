// Check the two desktop release pickers against Hub metadata without fetching model weights.
import { readFileSync } from 'node:fs';
import { z } from 'zod';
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
const models = RELEASE_GROUPS.flatMap((group) => group.models.map((model) => ({ ...model, backend: group.backend })));
const references = new Set<string>(VLLM_RELEASES.map((release) => release.value));
const repositories = new Set([...models.map((model) => model.repo), ...references]);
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
      if (model.backend === 'strata' && !strataPins.has([model.file, asset.size, asset.sha256].join(' '))) {
        throw new Error('the published file differs from the Inkling engine pin: ' + model.file);
      }
    }
    if (references.has(repo) && (!listing.siblings.some((file) => file.rfilename === 'config.json')
      || !listing.siblings.some((file) => file.rfilename.endsWith('.safetensors') && file.lfs !== undefined))) {
      throw new Error('missing configuration or safetensors weights');
    }
    console.log(repo, listing.sha);
  } catch (error) {
    console.error(repo, error instanceof Error ? error.message : String(error));
    process.exitCode = 1;
  }
}
