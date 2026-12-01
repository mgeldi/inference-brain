// The file of the model: its name and repository, and the path to copy. The page cannot open a file
// manager (the shell has no such command), so it does not offer to; "adopted, not copied" is not said
// because the catalog does not record how a file came to be there.
import { Check, Copy } from 'lucide-react';
import { memo } from 'react';

import { Button } from '../../components/ui/Button';
import { Card } from '../../components/ui/Card';
import { copyText } from '../../lib/copyText';
import { shownPath } from '../../lib/pathText';
import { useCopyFeedback } from '../../lib/useCopyFeedback';
import { useI18n } from '../../i18n/react';
import { basaltPackRelease } from '../huggingface/basaltPackRelease';
import type { ModelRow } from '../../api';

/** The last part of a path, whichever slash it was written with. */
export function baseName(path: string): string {
  return path.split(/[\\/]/).filter((part) => part !== '').at(-1) ?? path;
}

/** A model reference that is a repository (`owner/name`), not a path. */
function repoOf(row: ModelRow): string | null {
  const reference = row.source?.repo ?? row.model_ref;
  if (reference === null || reference === '' || reference.startsWith('/') || reference.startsWith('.') || reference.startsWith('~')) return null;
  return reference;
}

export const FileCard = memo(function FileCard({ row }: { readonly row: ModelRow }) {
  const { t } = useI18n();
  const { copied, copy } = useCopyFeedback();
  const path = row.local_path;
  const repo = repoOf(row);
  const release = basaltPackRelease(repo ?? undefined, row.source?.files[0] ?? baseName(row.file), row.backend_kind, undefined);
  const here = row.availability !== 'missing' && row.availability !== 'remote';
  return (
    <Card aria-label={t('modelDetail.file.title')}>
      <div className="grid gap-0.5 p-4">
        <span className="text-xs text-fg-3">{t('modelDetail.file.title')}</span>
        <span className="truncate font-mono text-code" title={shownPath(path ?? row.file)}>
          {baseName(row.file)}
        </span>
        {repo === null ? null : (
          <span className="truncate font-mono text-code text-fg-3" title={repo}>
            {repo}
          </span>
        )}
        {release !== null && (
          <span className="text-xs text-fg-2">{t('hf.download.basaltVersion', { version: release.compatibleSince ?? release.version })}</span>
        )}
        <div className="mt-2 flex items-center gap-2">
          {path !== null && here ? (
            <Button
              size="sm"
              variant="ghost"
              icon={copied ? Check : Copy}
              onClick={() => {
                void copy(() => copyText(path));
              }}
            >
              {copied ? t('modelDetail.file.copied') : t('modelDetail.file.copyPath')}
            </Button>
          ) : (
            <span className="text-xs text-fg-3">{t('modelDetail.file.notHere')}</span>
          )}
        </div>
      </div>
    </Card>
  );
});
