// The next part of a split model's download, started whichever screen is open. The Hugging Face
// panel asks for the parts one after another; when it was left (the wizard's step, the Models sheet
// closed), a model of two parts stopped after the first, with no row and nothing offered, while the
// panel had said the download goes on. The window keeps the parts still to come in the download's
// record (`downloadRecord.ts`) and this hook, mounted once for the window, starts the next part when
// one ends well. The panel, when it is on screen, does the same through the same claim, so a part
// is asked for once.
import { useEffect } from 'react';

import { useApi, useAppState } from '../../app/AppContext';
import { claimNextPart, downloadStateOf, readDownload, releaseClaim, rememberDownload } from './downloadRecord';

export function useDownloadContinuation(): void {
  const api = useApi();
  const jobs = useAppState((state) => state.product?.jobs ?? null);
  useEffect(() => {
    if (jobs === null) return;
    const record = readDownload();
    if (downloadStateOf(record, jobs, []).kind !== 'next' || record === null) return;
    const claimed = claimNextPart(record.job);
    if (claimed === null) return;
    const { next } = claimed;
    void api
      .dispatch({ action: 'download_model', repo: record.repo, file: next.file, expected_sha256: next.sha256, ...(next.add === null ? {} : { add: next.add }) })
      .then((job) => {
        rememberDownload({ ...claimed.download, job });
      })
      .catch(() => {
        releaseClaim(claimed);
      });
  }, [api, jobs]);
}
