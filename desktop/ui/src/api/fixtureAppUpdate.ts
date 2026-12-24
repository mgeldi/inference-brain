// The app update of the fixture page: `?update=ready` has a newer version the setup can install,
// `?update=manual` one this copy cannot, `?update=bad` one whose checksum is wrong. Without it the
// installed version is the newest.
import type { AppUpdate, AppUpdateApi } from './appUpdate';
import type { JobSnapshot, ProductAction } from './types';

const CURRENT = '0.10.0';
const NEWER = '0.11.0';
const BYTES = 48_000_000;

export interface AppUpdateHost {
  readonly newJob: (label: string, status: JobSnapshot['status']) => JobSnapshot;
  readonly patchJob: (id: string, patch: Partial<JobSnapshot>) => void;
  readonly jobStatus: (id: string) => JobSnapshot['status'] | null;
  readonly later: (milliseconds: number, work: () => void) => void;
  readonly quit: () => Promise<void>;
}

export class AppUpdateFixture {
  private readonly mode: string | null;
  private readonly host: AppUpdateHost;
  private known: AppUpdate;

  constructor(search: string, host: AppUpdateHost) {
    this.mode = new URLSearchParams(search).get('update');
    this.host = host;
    this.known = {
      current: CURRENT,
      newer: this.mode === null ? null : NEWER,
      way: this.mode === 'manual' ? 'manual' : 'setup',
      ready: false,
      automatic: true,
      checked_ms: this.mode === null ? null : Date.now(),
    };
  }

  readonly slice: AppUpdateApi = {
    facts: () => Promise.resolve(this.known),
    check: () => this.now({ checked_ms: Date.now() }),
    setAutomatic: (automatic) => this.now({ automatic }),
    install: () => this.host.quit(),
  };

  private now(change: Partial<AppUpdate>): Promise<AppUpdate> {
    this.known = { ...this.known, ...change };
    return Promise.resolve(this.known);
  }

  /** `download_app_update`: a job that takes a second and a half. */
  play(action: ProductAction): string | null {
    if (action.action !== 'download_app_update') return null;
    const { id } = this.host.newJob('Download the app update', 'running');
    const running = (): boolean => this.host.jobStatus(id) === 'running';
    this.host.patchJob(id, { stage: 'downloading', total_bytes: BYTES, downloaded_bytes: BYTES / 4, progress: 0.25 });
    this.host.later(1500, () => {
      if (!running()) return;
      if (this.mode === 'bad') {
        this.host.patchJob(id, { status: 'failed', stage: 'complete', error: 'release checksum mismatch' });
        return;
      }
      this.known = { ...this.known, ready: true };
      this.host.patchJob(id, { status: 'succeeded', stage: 'complete', downloaded_bytes: BYTES, progress: 1, result: { version: NEWER } });
    });
    return id;
  }
}
