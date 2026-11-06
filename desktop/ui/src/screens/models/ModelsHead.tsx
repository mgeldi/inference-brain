// The head of the page: the title, one line of facts (how many models, how much they take, what
// the fit is judged for) and the one action. The line is facts only: it says nothing the daemon did not.
import { Plus } from 'lucide-react';

import type { Machine } from './fit';
import { Button } from '../../components/ui/Button';
import { useI18n } from '../../i18n/react';
import { MIDDLE_DOT } from '../../lib/symbols';
import { bytesText, gbText } from './words';

interface ModelsHeadProps {
  readonly count: number;
  /** The weights on this PC, in bytes. */
  readonly bytes: number;
  readonly machine: Machine | null;
  /** The empty state has its own primary action, and a page has one. */
  readonly showAdd: boolean;
  readonly onAdd: () => void;
}

const MIB_PER_GIB = 1024;
const BYTES_PER_GIB = 1024 ** 3;

export function ModelsHead({ count, bytes, machine, showAdd, onAdd }: ModelsHeadProps) {
  const i18n = useI18n();
  const { t, tn } = i18n;
  const gpuMib = machine?.gpuMib ?? null;
  const ramBytes = machine?.ramBytes ?? null;
  const gpu = gpuMib === null ? null : gbText(i18n, gpuMib / MIB_PER_GIB);
  const ram = ramBytes === null ? null : gbText(i18n, ramBytes / BYTES_PER_GIB);
  const facts = [
    tn('models.countOnPc', count),
    ...(bytes > 0 ? [bytesText(bytes, i18n)] : []),
    ...(gpu !== null && ram !== null ? [t('models.fitFor', { gpu, ram })] : []),
    ...(gpu !== null && ram === null ? [t('models.fitForGpu', { gpu })] : []),
  ];
  return (
    <div className="mb-6 flex items-start gap-4">
      <div className="min-w-0">
        <h1 className="m-0 text-xl font-semibold">{t('models.title')}</h1>
        <p className="mt-1 mb-0 max-w-[72ch] text-fg-2 tabular-nums">{facts.join(` ${MIDDLE_DOT} `)}</p>
      </div>
      {showAdd ? (
        <div className="ml-auto flex flex-none items-center gap-1.5">
          <Button variant="primary" icon={Plus} onClick={onAdd}>
            {t('models.add')}
          </Button>
        </div>
      ) : null}
    </div>
  );
}
