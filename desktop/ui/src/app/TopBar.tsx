// The 48 px bar at the top of the panel: where the person is (a section icon and a breadcrumb)
// and, at the right, only global quiet things. Page actions belong in the page head.
import { Link, useLocation, useParams } from 'react-router';

import { Icon } from '../components/ui/Icon';
import { PlainPill } from '../components/ui/Tag';
import { SLASH_SEPARATOR } from '../lib/symbols';
import { useI18n } from '../i18n/react';
import { ENGINES, ENGINE_MODELS, MODELS, MODEL_DETAIL, pageOf } from './routes';
import { useAppState } from './AppContext';

/** Whether this build shows sample data (the fixture build draws the "Sample data" pill). */
const SAMPLE_DATA = import.meta.env.VITE_IB_API === 'fixture';

/** The model a `/models/:key` page is about, by its shown name. */
function useModelName(): string {
  const { key = '' } = useParams();
  // The name, not the dashboard: the bar renders when the name changes, not on every tick.
  const name = useAppState((state) => state.dashboard?.models.models.find((row) => row.key === key)?.display_name);
  return name === undefined || name === '' ? key : name;
}

function Crumbs() {
  const { dynamic } = useI18n();
  const { pathname } = useLocation();
  const page = pageOf(pathname);
  const modelName = useModelName();
  const parent = page === MODEL_DETAIL ? MODELS : page === ENGINE_MODELS ? ENGINES : null;
  return (
    <ol className="m-0 flex min-w-0 list-none items-center gap-2 p-0 font-medium text-fg-2">
      <li className="flex flex-none items-center gap-2">
        <Icon icon={page.icon} />
        {parent !== null ? (
          <Link to={parent.path} className="rounded-sm hover:text-fg max-[639px]:sr-only">
            {dynamic(parent.title)}
          </Link>
        ) : null}
      </li>
      {parent !== null ? (
        <li aria-hidden="true" className="flex-none text-fg-3 max-[639px]:hidden">
          {SLASH_SEPARATOR}
        </li>
      ) : null}
      <li aria-current="page" className="min-w-0 truncate font-medium text-fg">
        {page === MODEL_DETAIL ? modelName : dynamic(page.title)}
      </li>
    </ol>
  );
}

/** The top bar of the panel. */
export function TopBar() {
  const { t } = useI18n();
  return (
    <header className="flex h-(--ib-topbar-h) flex-none items-center gap-2.5 rounded-t-xl border-b border-line bg-panel pr-4 pl-5">
      <nav aria-label={t('nav.breadcrumb')} className="min-w-0">
        <Crumbs />
      </nav>
      <div className="ml-auto flex items-center gap-2">
        {SAMPLE_DATA ? (
          <PlainPill title={t('topbar.sampleDataTitle')} className="max-[639px]:hidden">
            {t('topbar.sampleData')}
          </PlainPill>
        ) : null}
      </div>
    </header>
  );
}
