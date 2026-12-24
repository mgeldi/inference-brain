// The update of the app itself (`AppUpdate` of src/product/app_update.rs): the version that runs, a
// newer one when it is published, and how this copy gets it. The shell answers it with `app_update`,
// `app_update_check`, `app_update_set` and `app_update_install`; the file itself comes with the
// product action `download_app_update`, a job like every other download.
import { z } from 'zod';

export const AppUpdateSchema = z.object({
  current: z.string(),
  newer: z.string().nullable(),
  /** `manual` (and any way this build does not know) is a copy the app does not replace. */
  way: z.enum(['setup', 'package', 'manual']).catch('manual'),
  /** The newer version is downloaded and its checksum was right. */
  ready: z.boolean(),
  /** The app looks by itself once a day. */
  automatic: z.boolean(),
  checked_ms: z.number().nullable(),
});
export type AppUpdate = z.output<typeof AppUpdateSchema>;

export interface AppUpdateApi {
  /** What is known; nothing is asked of the network. */
  facts(): Promise<AppUpdate>;
  /** Asks the release page now. */
  check(): Promise<AppUpdate>;
  setAutomatic(automatic: boolean): Promise<AppUpdate>;
  /** Stops the app and lets the downloaded version take over. */
  install(): Promise<void>;
}

/** The page of the release of `version`: what is new, and its files. */
export function releasePage(version: string): string {
  return `https://github.com/mgeldi/inference-brain/releases/tag/v${version}`;
}
