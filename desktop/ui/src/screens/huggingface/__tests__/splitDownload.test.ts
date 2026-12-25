import { describe, expect, it } from 'vitest';

import { HubFileSchema, type HubFile, type RepoHit } from '../../../api/huggingface';
import { downloadOf, tooLarge } from '../model';

// A split quant is one choice whose one download fetches every part; a choice larger than what the check compares with needs the person's word.

const GIB = 1024 ** 3;

function split(sha: (index: number) => string | null): HubFile {
  return HubFileSchema.parse({
    path: 'Q4/Big-Q4_K_M-00001-of-00003.gguf',
    quant: 'Q4_K_M',
    role: 'model',
    bytes: 60 * GIB,
    sha256: sha(1),
    parts: [1, 2, 3].map((index) => ({ path: `Q4/Big-Q4_K_M-0000${String(index)}-of-00003.gguf`, bytes: 20 * GIB, sha256: sha(index) })),
  });
}

describe('a split quant', () => {
  it('is one download of the first part, with the others beside it', () => {
    expect(downloadOf(split((index) => String(index).repeat(64)))).toEqual({
      file: 'Q4/Big-Q4_K_M-00001-of-00003.gguf',
      sha256: '1'.repeat(64),
      parts: [2, 3].map((index) => ({ file: `Q4/Big-Q4_K_M-0000${String(index)}-of-00003.gguf`, expected_sha256: String(index).repeat(64) })),
    });
  });

  it('is not downloaded when a part publishes no checksum, and a single file is one download', () => {
    expect(downloadOf(split((index) => (index === 2 ? null : 'a'.repeat(64))))).toBeNull();
    const single = HubFileSchema.parse({ path: 'Big.gguf', quant: null, role: 'model', bytes: GIB, sha256: 'b'.repeat(64) });
    expect(downloadOf(single)).toEqual({ file: 'Big.gguf', sha256: 'b'.repeat(64), parts: [] });
  });

  it('larger than the card the check compares with asks for the person’s word', () => {
    const repo = { fit: { chosen: null, reason: '', budget: { gpu: 'Card', bytes: 32 * GIB }, reserve_bytes: 2 * GIB } } as unknown as RepoHit;
    expect(tooLarge(repo, split(() => 'c'.repeat(64)))).toBe(true);
    expect(tooLarge(repo, { ...split(() => 'c'.repeat(64)), bytes: 29 * GIB })).toBe(false);
    expect(tooLarge({ fit: null } as unknown as RepoHit, split(() => 'c'.repeat(64)))).toBe(false);
  });
});
