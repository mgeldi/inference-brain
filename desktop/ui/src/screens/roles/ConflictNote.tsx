// The warning of two roles that share a model and not its mode: a request that moves between them
// restarts the model. It names the roles, says how long a restart takes when the model's last start
// says so, and what the dwell does to a request that comes too soon.
import { TriangleAlert } from 'lucide-react';

import { Icon } from '../../components/ui/Icon';
import { useI18n } from '../../i18n/react';
import type { RoleEntry } from './model';

interface ConflictNoteProps {
  readonly modelName: string;
  readonly others: readonly RoleEntry[];
  /** The dwell of the routed switch, in seconds; `0` is none. */
  readonly dwellSeconds: number;
  /** How long the model's last start took, in seconds, when the daemon says. */
  readonly startSeconds: number | null;
}

export function ConflictNote({ modelName, others, dwellSeconds, startSeconds }: ConflictNoteProps) {
  const { t, format } = useI18n();
  const names = format.list(others.map((role) => t('roles.editor.quoted', { text: role.name })));
  const about = startSeconds === null ? '' : t('roles.editor.warn.about', { time: format.duration(startSeconds * 1000) });
  const dwell = dwellSeconds > 0 ? t('roles.editor.warn.dwell', { dwell: format.duration(dwellSeconds * 1000) }) : '';
  return (
    <div className="grid grid-cols-[16px_minmax(0,1fr)] gap-x-2.5 gap-y-1 rounded-lg border border-line bg-panel p-3" data-conflict="">
      <Icon icon={TriangleAlert} size={16} className="mt-0.5 text-warn" />
      <p className="m-0 font-medium">{t('roles.editor.warn.title', { model: modelName, roles: names })}</p>
      <p className="col-start-2 m-0 text-xs leading-[18px] text-fg-2">
        {t('roles.editor.warn.body', { model: modelName, about })} {dwell}
      </p>
    </div>
  );
}
