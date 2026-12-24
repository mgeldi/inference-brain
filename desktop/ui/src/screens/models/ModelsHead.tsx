// The head of the page: the title, one line of facts (how many models, how much they take, what
// the fit is judged for) and the one action. The line is facts only: it says nothing the daemon did not.
import { ChevronDown, FolderOpen, Plus } from 'lucide-react';
import { DropdownMenu } from 'radix-ui';
import { Link } from 'react-router';
import { useApi } from '../../app/AppContext';
import { engineModelsPath } from '../../app/routes';
import { MENU_ITEM, MENU_META, MENU_PANEL } from '../../components/ui/menuStyles';
import type { ProductSnapshot } from '../../api';
import { blockedWords, engineOptions } from '../engines/engineAccess';
import { FAMILIES } from '../engines/model';
import { engineLabel } from '../engines/words';

import type { Machine } from './fit';
import { Button } from '../../components/ui/Button';
import { useI18n } from '../../i18n/react';
import { MIDDLE_DOT } from '../../lib/symbols';
import { bytesText } from './words';
import { BYTES_PER_GIB, gbFromMib, gbText } from '../../lib/size';

interface ModelsHeadProps {
  readonly product: ProductSnapshot | null;
  readonly count: number;
  /** The weights on this PC, in bytes. */
  readonly bytes: number;
  readonly machine: Machine | null;
  /** The empty state has its own primary action, and a page has one. */
  readonly showAdd: boolean;
  readonly onAdd: () => void;
}


export function ModelsHead({ product, count, bytes, machine, showAdd, onAdd }: ModelsHeadProps) {
  const i18n = useI18n();
  const { t, tn } = i18n;
  const api = useApi();
  const engines = product === null ? FAMILIES.flatMap((family) => family.backends).map((backend) => ({ backend, access: null })) : engineOptions(product);
  const gpuMib = machine?.gpuMib ?? null;
  const ramBytes = machine?.ramBytes ?? null;
  const gpu = gpuMib === null ? null : gbFromMib(i18n, gpuMib);
  const ram = ramBytes === null ? null : gbText(i18n, ramBytes / BYTES_PER_GIB);
  const facts = [
    tn('models.countOnPc', count),
    ...(bytes > 0 ? [bytesText(bytes, i18n)] : []),
    ...(gpu !== null && ram !== null ? [t('models.fitFor', { gpu, ram })] : []),
    ...(gpu !== null && ram === null ? [t('models.fitForGpu', { gpu })] : []),
  ];
  return (
    <div className="mb-6 flex flex-wrap items-start gap-4">
      <div className="min-w-0">
        <h1 className="m-0 text-xl font-semibold">{t('models.title')}</h1>
        <p className="mt-1 mb-0 max-w-[72ch] text-fg-2 tabular-nums">{facts.join(` ${MIDDLE_DOT} `)}</p>
      </div>
      <div className="ml-auto flex flex-wrap items-center gap-1.5">
        {/* The shell names the folder and opens it; a refusal is a line of its log. */}
        <Button icon={FolderOpen} onClick={() => { void api.shell.openModelsFolder().catch(() => undefined); }}>{t('models.openFolder')}</Button>
        <DropdownMenu.Root>
          <DropdownMenu.Trigger asChild>
            <Button icon={ChevronDown}>{t('models.browseByEngine')}</Button>
          </DropdownMenu.Trigger>
          <DropdownMenu.Portal>
            <DropdownMenu.Content align="end" sideOffset={4} className={MENU_PANEL}>
              {engines.map(({ backend, access }) => {
                // An engine that cannot run here still leads to its models when it has any.
                const blocked = access?.state === 'blocked' && !(product?.catalog.models.some((model) => model.backend === backend) ?? false);
                return (
                  <DropdownMenu.Item key={backend} asChild={!blocked} disabled={blocked} className={MENU_ITEM}>
                    {blocked ? <>{engineLabel(i18n, backend)}<span className={MENU_META}>{blockedWords(i18n, access)}</span></>
                      : <Link to={engineModelsPath(backend)}>{engineLabel(i18n, backend)}</Link>}
                  </DropdownMenu.Item>
                );
              })}
            </DropdownMenu.Content>
          </DropdownMenu.Portal>
        </DropdownMenu.Root>
        {showAdd && (
          <Button variant="primary" icon={Plus} onClick={onAdd}>
            {t('models.add')}
          </Button>
        )}
      </div>
    </div>
  );
}
