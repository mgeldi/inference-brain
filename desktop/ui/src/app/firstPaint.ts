import type { IbApi } from '../api';

/** What the page needs of the browser to wait for a frame: `requestAnimationFrame`, or a stand-in. */
export type FrameScheduler = (callback: () => void) => unknown;

/** The part of the API the report uses. */
export type ShellReport = Pick<IbApi['shell'], 'appReady'>;

function nextFrame(schedule: FrameScheduler): Promise<void> {
  return new Promise((resolve) => {
    schedule(() => {
      resolve();
    });
  });
}

/**
 * Tells the shell that the page has painted. The shell's first-paint watchdog (8 s after the window
 * is first shown) names the blank window of WebKitGTK with the NVIDIA driver; this
 * is the report that stands it down.
 *
 * Two animation frames after the first render: the first runs before the browser paints the
 * committed tree, the second after that frame was painted. A page that never gets a frame, which is
 * what a blank window is, never reports.
 */
export async function reportFirstPaint(
  api: { readonly shell: ShellReport },
  schedule: FrameScheduler = (callback) => requestAnimationFrame(callback),
): Promise<void> {
  await nextFrame(schedule);
  await nextFrame(schedule);
  await api.shell.appReady();
}
