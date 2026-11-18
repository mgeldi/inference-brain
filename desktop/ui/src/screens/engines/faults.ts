// Why an install stopped, in the window's language. The product service puts a stable word in the
// `result` of a failed job (`error_code`, with `found` and `wanted` for a Python that cannot run the
// engine or a tool that cannot build it); the catalog words it (`engines.fault.*`). A job without a
// code, or with one this build has no words for, says what the daemon said, in the daemon's English.
import { z } from 'zod';

import type { JobSnapshot } from '../../api';
import type { MessageKey } from '../../i18n';

const KEYS = {
  package_not_found: 'engines.fault.package_not_found',
  download_interrupted: 'engines.fault.download_interrupted',
  disk_full: 'engines.fault.disk_full',
  checksum_mismatch: 'engines.fault.checksum_mismatch',
  permission_denied: 'engines.fault.permission_denied',
  python_venv_missing: 'engines.fault.python_venv_missing',
  python_unsupported: 'engines.fault.python_unsupported',
  python_not_found: 'engines.fault.python_not_found',
  python_missing: 'engines.fault.python_missing',
  strata_no_card: 'engines.fault.strata_no_card',
  strata_driver_old: 'engines.fault.strata_driver_old',
  strata_card_old: 'engines.fault.strata_card_old',
  strata_figures_unknown: 'engines.fault.strata_figures_unknown',
  basalt_gpu_incompatible: 'engines.fault.basalt_gpu_incompatible',
  basalt_gpu_unknown: 'engines.fault.basalt_gpu_unknown',
  basalt_driver_old: 'engines.fault.basalt_driver_old',
  install_timeout: 'engines.fault.install_timeout',
  check_failed: 'engines.fault.check_failed',
  installer_failed: 'engines.fault.installer_failed',
  runtime_running: 'engines.fault.runtime_running',
  runtime_state_unknown: 'engines.fault.runtime_state_unknown',
  version_folder_kept: 'engines.fault.version_folder_kept',
  build_tools_missing: 'engines.fault.build_tools_missing',
  build_tool_old: 'engines.fault.build_tool_old',
  build_compiler_refused: 'engines.fault.build_compiler_refused',
  build_libraries_missing: 'engines.fault.build_libraries_missing',
  build_failed: 'engines.fault.build_failed',
  plan_not_current: 'engines.fault.plan_not_current',
} as const satisfies Record<string, MessageKey>;

/** The causes the window has words for. */
export type FaultCode = keyof typeof KEYS;

/** The fault's message and the values its placeholders take. */
export interface Fault {
  readonly code: FaultCode;
  readonly key: (typeof KEYS)[FaultCode];
  /**
   * `found` and `wanted` are the Python the PC has and the range the engine needs, or the NVIDIA driver (or the card's capability) and the driver it needs,
   * or the tool that is too old (`CMake 3.22.1`, `found`) and the version it needs (`wanted`), or the build of `nvcc` that makes faulty code (`found`, `13.2.51`) and
   * the first that does not (`wanted`, `13.2.86`: a build of the compiler, not a version of the toolkit); for a build that finds programs or libraries missing,
   * `wanted` is their names (`nvcc, ninja`). Empty for the causes that do not name them.
   */
  readonly values: { readonly found: string; readonly wanted: string };
}

const ResultSchema = z.object({ error_code: z.string(), found: z.string().optional(), wanted: z.string().optional() });

function isCode(code: string): code is FaultCode {
  return Object.hasOwn(KEYS, code);
}

/** The fault a failed job names, or `null` when it names none this build can word. */
export function faultOf(job: JobSnapshot | null): Fault | null {
  if (job === null || job.status === 'succeeded') return null;
  const parsed = ResultSchema.safeParse(job.result);
  if (!parsed.success || !isCode(parsed.data.error_code)) return null;
  const { error_code: code, found, wanted } = parsed.data;
  return { code, key: KEYS[code], values: { found: found ?? '', wanted: wanted ?? '' } };
}
