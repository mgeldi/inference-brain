// The head of the page: the title, one sentence of what a role is and the one action. A role points
// at a model, so with no model in the catalog the action says why it cannot be used, dimmed, in place.
import { Plus } from 'lucide-react';

import { Button } from '../../components/ui/Button';
import { useI18n } from '../../i18n/react';
import { ReasonButton } from '../engines/ReasonButton';

interface RolesHeadProps {
  /** There is a model a role could name. */
  readonly canAdd: boolean;
  /** The daemon does not answer, so nothing can be written. */
  readonly disabled: boolean;
  readonly onAdd: () => void;
}

export function RolesHead({ canAdd, disabled, onAdd }: RolesHeadProps) {
  const { t } = useI18n();
  return (
    <div className="mb-6 flex items-start gap-4 max-[699px]:flex-wrap">
      <div className="min-w-0">
        <h1 className="m-0 text-xl font-semibold">{t('roles.title')}</h1>
        <p className="mt-1 mb-0 max-w-[72ch] text-fg-2">{t('roles.intro')}</p>
      </div>
      <div className="ml-auto flex flex-none items-center gap-1.5">
        {canAdd ? (
          <Button variant="primary" icon={Plus} disabled={disabled} onClick={onAdd}>
            {t('roles.add')}
          </Button>
        ) : (
          <ReasonButton variant="primary" size="md" icon={Plus} label={t('roles.add')} reason={t('roles.addNeedsModel')} />
        )}
      </div>
    </div>
  );
}
