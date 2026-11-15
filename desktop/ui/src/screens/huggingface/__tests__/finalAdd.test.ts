import { describe, expect, it } from 'vitest';

import { DownloadResultSchema } from '../../../api/huggingface';
import { errorCodeOf } from '../../models/addModel';
import { finalAdd } from '../useHuggingFace';

// After the pack tool refused a file, "Add again" met the same refusal (2026-11-14): a refusal of the
// file itself offers no retry, every other failure keeps it.
describe('a failed add that a retry cannot help', () => {
  it('is the pack tool refusing the file or the engine running no such model', () => {
    expect(finalAdd('strata_cannot_pack')).toBe(true);
    expect(finalAdd('strata_cannot_run')).toBe(true);
    for (const code of ['model_file_taken', 'validator', '', null, undefined]) expect(finalAdd(code), String(code)).toBe(false);
  });
  it('reads the code from the download result and from an action result', () => {
    const result = DownloadResultSchema.parse({ repo: 'r', file: 'f', path: 'p', bytes: 1, sha256: 'x', licence: 'mit', added: null, add_error: 'no', add_error_code: 'strata_cannot_pack' });
    expect(finalAdd(result.add_error_code)).toBe(true);
    expect(errorCodeOf({ error_code: 'strata_cannot_pack' })).toBe('strata_cannot_pack');
    expect(errorCodeOf(null)).toBeNull();
  });
});
