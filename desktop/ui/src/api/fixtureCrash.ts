// The crash folder of the fixture page, answered as the shell answers it. FIXTURE-ONLY — nothing here
// is in the production bundle (the dist audit finds no trace of it).
//
// One crash is drawn: a model whose file has no look-ahead head (MTP), which is the case the owner
// reported. The lines are the backend's own, in the order it wrote them, and they carry the words the
// real read keeps (`src/desktop/crash.rs` in the library: a spaced ` E `, a spaced ` W `, `error`,
// `failed`, `exiting`), so the window shows the same dialog, with the same lines and the same plain
// line under them, over the fixture and over a crash of a real model.
import { IbError } from './api';
import type { CrashSummary } from './crash';
import type { Dashboard } from './types';

/** The lines of the fixture's crash, oldest first: the launch asks the file for MTP, and the file has none. */
const MTP_LINES: readonly string[] = [
  '0.000.121 I llama_api_init: backend [CUDA] initialized',
  '0.000.204 I load_backend: loaded CPU, 0 plugins',
  '0.000.209 I load_backend: loaded CUDA backend',
  '0.241.980 I ggml_mmap_init: n_vocab = 151936, n_layer = 40, n_embd = 4096',
  '0.243.050 E gguf_fill_tensor: model file bonsai-8b-q4_k_m.gguf does not contain MTP layers (1 requested, 0 present)',
  '0.243.061 E load_backend: gguf_fill_tensor failed with status 1',
  '0.243.062 E load_model: failed to load bonsai-8b-q4_k_m.gguf',
  '0.243.063 I main: exiting',
];

/**
 * The crash summary of `path`: the one folder this scenario names (`status.last_crash_log_dir`), and
 * no other. A page that asks for a folder the daemon never named is refused in words with the shell's
 * `crash_path` kind, which is what the shell answers for a path outside the product's own log directory.
 */
export function crashSummaryOf(dashboard: Dashboard | null, path: string): CrashSummary {
  const named = dashboard?.status.last_crash_log_dir ?? '';
  if (named === '') throw new IbError('refused', 'This scenario names no crash folder.', 'crash_path');
  if (path !== named) throw new IbError('refused', 'That folder is not a crash folder of this install.', 'crash_path');
  return { path, lines: MTP_LINES };
}

/** The fixture's answer of `open_crash_folder`, recorded so a test can see the folder was opened. */
export const OPEN_CRASH_FOLDER_CALL = 'shell.openCrashFolder';
