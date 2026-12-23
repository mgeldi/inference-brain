import { describe, expect, it } from 'vitest';
import type { HubFile } from '../../../api/huggingface';
import { blockOf, engineDecides } from '../model';
import { artifactReview, type ReleaseChoice } from '../releaseModels';

describe('reviewed community weights', () => {
  const shaA = 'a'.repeat(64);
  const shaB = 'b'.repeat(64);
  const release: ReleaseChoice = {
    repo: 'example/custom', file: 'model-00001-of-00002.gguf', version: 'b13677',
    backend: 'llama-cpp', label: 'Custom model', group: 'llama.cpp', reviewedShards: [shaA, shaB],
  };
  const first = { path: release.file, bytes: 40, sha256: shaA };
  const last = { path: 'model-00002-of-00002.gguf', bytes: 60, sha256: shaB };
  const file: HubFile = {
    path: release.file, bytes: 100, quant: 'Q4_K_M', role: 'model', sha256: shaA,
    parts: [first, last],
  };

  it('recognises the reviewed build only when every file still matches', () => {
    const reviewed = artifactReview(release, 'Example/Custom', file);
    expect(reviewed).toBe('matched');
    const repo = { repo: release.repo, downloads: 0, likes: 0, note: null, gated: false, licence: 'apache-2.0',
      files: [file], fit: null, model_folder: null, task: null, architecture: 'adapter' };
    expect(engineDecides(repo, 'freetoken')).toBe(true);
    const forFreeToken = { ...release, backend: 'freetoken' };
    expect(engineDecides(repo, 'freetoken', artifactReview(forFreeToken, repo.repo, file))).toBe(false);
    expect(blockOf(repo, file, false)).toBe('noEngine');
    // Files the publisher replaced are a note, never a block.
    expect(engineDecides(repo, 'llama-cpp', 'changed')).toBe(true);
    expect(blockOf(repo, file, true)).toBeNull();
    expect(artifactReview(release, release.repo, { ...file, parts: [first, { ...last, sha256: shaA }] })).toBe('changed');
    expect(artifactReview(release, release.repo, { ...file, parts: [first] })).toBe('changed');
    expect(artifactReview(release, 'example/other', file)).toBeNull();
  });

  it('checks a single-file release and leaves an unreviewed choice available for normal import', () => {
    const single = { ...file, parts: [] };
    expect(artifactReview({ ...release, reviewedShards: [shaA] }, release.repo, single)).toBe('matched');
    expect(artifactReview(null, release.repo, single)).toBeNull();
  });
});
