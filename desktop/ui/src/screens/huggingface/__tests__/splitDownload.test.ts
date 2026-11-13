import { describe, expect, it } from 'vitest';

import { HubFileSchema, type HubFile, type RepoHit } from '../../../api/huggingface';
import type { DownloadAdd } from '../../../api';
import { downloadsOf, tooLarge } from '../model';

// WIN-222: a split quant is one choice whose download fetches every part, the first one (with the
// row) last; a choice larger than what the check compares with needs the person's word.

const GIB = 1024 ** 3;
const ADD: DownloadAdd = { key: 'big', display_name: 'Big', backend: 'llama-cpp', runtime_id: 'llama-cpp', context: 8192, fields: {} };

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
  it('downloads every part, the first one last and only it with the row', () => {
    const plan = downloadsOf(split((index) => String(index).repeat(64)), ADD);
    expect(plan?.map((part) => part.file)).toEqual(['Q4/Big-Q4_K_M-00002-of-00003.gguf', 'Q4/Big-Q4_K_M-00003-of-00003.gguf', 'Q4/Big-Q4_K_M-00001-of-00003.gguf']);
    expect(plan?.map((part) => part.add)).toEqual([null, null, ADD]);
  });

  it('is not downloaded when a part publishes no checksum, and a single file is one download', () => {
    expect(downloadsOf(split((index) => (index === 2 ? null : 'a'.repeat(64))), ADD)).toBeNull();
    const single = HubFileSchema.parse({ path: 'Big.gguf', quant: null, role: 'model', bytes: GIB, sha256: 'b'.repeat(64) });
    expect(downloadsOf(single, ADD)).toEqual([{ file: 'Big.gguf', sha256: 'b'.repeat(64), add: ADD }]);
  });

  it('larger than the card the check compares with asks for the person’s word', () => {
    const repo = { fit: { chosen: null, reason: '', budget: { gpu: 'Card', bytes: 32 * GIB }, reserve_bytes: 2 * GIB } } as unknown as RepoHit;
    expect(tooLarge(repo, split(() => 'c'.repeat(64)))).toBe(true);
    expect(tooLarge(repo, { ...split(() => 'c'.repeat(64)), bytes: 29 * GIB })).toBe(false);
    expect(tooLarge({ fit: null } as unknown as RepoHit, split(() => 'c'.repeat(64)))).toBe(false);
  });
});
