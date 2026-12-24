// The sidebar: the workspace button, the search field that opens the palette, the pages (Start,
// Models, then the "Advanced" group), and at the foot the live-model card, the theme switch and
// the two buttons that unload the model and pause loading.
// Below 960 px it is a 56 px rail: icons only, the labels in tooltips.
import { Moon, Search, Sun } from 'lucide-react';
import type { LucideIcon } from 'lucide-react';
import { Link, NavLink } from 'react-router';

import { LiveModelCard } from '../components/domain/LiveModelCard';
import { IconButton } from '../components/ui/Button';
import { Icon } from '../components/ui/Icon';
import { Kbd } from '../components/ui/Tag';
import { Tooltip } from '../components/ui/Tooltip';
import { cn } from '../lib/cn';
import { useI18n } from '../i18n/react';
import { ADVANCED_PAGES, ENGINES, HOME, MAIN_PAGES, MODELS, type PageInfo } from './routes';
import { useAppState, useLive, useStore } from './AppContext';
import { describeLive, setupPending } from './liveState';
import { useDocumentTheme } from './preferences';
import { ResourceMeter } from './ResourceMeter';
import { ModelControls } from './ModelControls';
import { usePalette } from './PaletteContext';
import { AppUpdateCard } from './AppUpdateCard';
import { useEngineUpdates } from './useEngineUpdates';
import { useRail } from './useRail';
import { WorkspaceMenu } from './WorkspaceMenu';

const SHORTCUT: Readonly<Record<string, 'nav.shortcutHome' | 'nav.shortcutModels'>> = {
  [HOME.path]: 'nav.shortcutHome',
  [MODELS.path]: 'nav.shortcutModels',
};

const ITEM =
  'group relative flex h-(--ib-row-nav) w-full items-center gap-2.5 rounded-md px-2.5 text-left font-medium text-fg-2 transition-colors duration-(--ib-duration-fast) hover:bg-hover hover:text-fg aria-[current=page]:bg-surface-2 aria-[current=page]:text-fg aria-[current=page]:shadow-hi max-[959px]:mx-auto max-[959px]:w-10 max-[959px]:justify-center max-[959px]:px-0';

interface NavItemProps {
  readonly page: PageInfo;
  readonly icon: LucideIcon;
  /** A count in `fg-3` at the right (the number of models). */
  readonly count?: number;
  /** How many updates wait on the page: a dot and the number at the right. */
  readonly updates?: number;
}

/** The dot and the number of a page with updates; the rail has room for the dot alone. */
function UpdatesMark({ count }: { readonly count: number }) {
  const { tn, format } = useI18n();
  return (
    <span className="ml-auto inline-flex items-center gap-1.5 text-xs text-fg-2 tabular-nums max-[959px]:absolute max-[959px]:top-1.5 max-[959px]:right-1.5" data-nav-updates>
      <i aria-hidden="true" className="size-1.5 rounded-full bg-iris" />
      <span aria-hidden="true" className="max-[959px]:hidden">{format.number(count)}</span>
      <span className="sr-only">{tn('nav.updates', count)}</span>
    </span>
  );
}

/** One page of the sidebar. The shortcut fades in on hover and focus, over the count if there is one. */
function NavItem({ page, icon, count, updates = 0 }: NavItemProps) {
  const { t, tn, dynamic, format } = useI18n();
  const rail = useRail();
  const shortcut = SHORTCUT[page.path];
  const label = dynamic(page.title);
  const link = (
    <NavLink to={page.path} end={page.path === HOME.path} className={ITEM}>
      <Icon icon={icon} />
      <span className="max-[959px]:sr-only">{label}</span>
      {count === undefined && shortcut === undefined ? null : (
        <span className="relative ml-auto grid justify-items-end max-[959px]:hidden">
          {count === undefined ? null : (
            <span
              className={cn(
                'col-start-1 row-start-1 text-xs font-normal text-fg-3 tabular-nums',
                shortcut !== undefined && 'transition-opacity duration-(--ib-duration-fast) group-hover:opacity-0 group-focus-visible:opacity-0',
              )}
            >
              {format.number(count)}
            </span>
          )}
          {shortcut === undefined ? null : (
            <Kbd
              aria-hidden="true"
              className="col-start-1 row-start-1 opacity-0 transition-opacity duration-(--ib-duration-fast) group-hover:opacity-100 group-focus-visible:opacity-100"
            >
              {t(shortcut)}
            </Kbd>
          )}
        </span>
      )}
      {updates > 0 ? <UpdatesMark count={updates} /> : null}
    </NavLink>
  );
  if (rail) return <Tooltip content={updates > 0 ? `${label}: ${tn('nav.updates', updates)}` : label} side="right">{link}</Tooltip>;
  return updates > 0 ? <Tooltip content={tn('nav.updates', updates)} side="right">{link}</Tooltip> : link;
}

function SearchField() {
  const { t } = useI18n();
  const palette = usePalette();
  const rail = useRail();
  const button = (
    <button
      type="button"
      aria-keyshortcuts="Control+K"
      onClick={(event) => {
        palette.open(event.currentTarget);
      }}
      className="mt-2 mb-3 flex h-(--ib-h-md) w-full items-center gap-2 rounded-md border border-line bg-surface pr-1.5 pl-2.5 text-xs whitespace-nowrap text-fg-3 shadow-hi transition-colors duration-(--ib-duration-fast) hover:border-line-strong hover:text-fg-2 max-[959px]:mx-auto max-[959px]:w-10 max-[959px]:justify-center max-[959px]:px-0"
    >
      <Icon icon={Search} />
      <span className="min-w-0 truncate max-[959px]:sr-only">{t('search.field')}</span>
      <Kbd aria-hidden="true" className="ml-auto flex-none max-[959px]:hidden">
        {t('search.shortcut')}
      </Kbd>
    </button>
  );
  return rail ? <Tooltip content={t('search.open')} kbd={t('search.shortcut')} side="right">{button}</Tooltip> : button;
}

function LiveCard() {
  const i18n = useI18n();
  const live = useLive({ stoppedByUser: true });
  const words = describeLive(live, i18n);
  return (
    <Link to={HOME.path} className="group block rounded-lg max-[959px]:mx-auto max-[959px]:w-10">
      <span className="sr-only">{i18n.t('live.card')}</span>
      <LiveModelCard state={live.glyph} name={words.name} detail={words.detail} />
    </Link>
  );
}

/** The last row: the theme switch, and the two buttons of the model. */
function FootRow() {
  const { t } = useI18n();
  const store = useStore();
  const toLight = useDocumentTheme() === 'dark';
  return (
    <div className="mt-2.5 flex items-center justify-between gap-1.5 text-fg-3 max-[959px]:flex-col">
      <IconButton
        icon={toLight ? Sun : Moon}
        label={toLight ? t('workspace.toLight') : t('workspace.toDark')}
        onClick={() => {
          void store.setPrefs({ theme: toLight ? 'light' : 'dark' });
        }}
      />
      <ModelControls />
    </div>
  );
}

/** The window's left side. */
export function Sidebar() {
  const { t } = useI18n();
  // A catalog without models serves no count: the daemon keeps the rows it had.
  // An archived card is a card, not a model on this PC: the count is the head's.
  const updates = useEngineUpdates();
  const modelCount = useAppState((state) =>
    setupPending(state.product) ? 0 : (state.dashboard?.models.models.filter((row) => row.availability !== 'archived').length ?? 0),
  );
  return (
    <aside aria-label={t('nav.sidebar')} className="sticky top-0 flex h-screen min-h-0 flex-col overflow-y-auto px-2.5 pt-2.5 pb-3 max-[959px]:px-2">
      <WorkspaceMenu />
      <SearchField />
      <nav aria-label={t('nav.sections')} className="flex flex-col gap-px">
        {MAIN_PAGES.map((page) => (
          <NavItem key={page.path} page={page} icon={page.icon} {...(page.path === MODELS.path && modelCount > 0 ? { count: modelCount } : {})} />
        ))}
        <div className="px-2.5 pt-4 pb-1.5 text-xs leading-4 font-medium text-fg-3 max-[959px]:hidden">{t('nav.advanced')}</div>
        <div aria-hidden="true" className="mx-3 my-2 hidden h-px bg-line max-[959px]:block" />
        {ADVANCED_PAGES.map((page) => (
          <NavItem key={page.path} page={page} icon={page.icon} {...(page.path === ENGINES.path ? { updates } : {})} />
        ))}
      </nav>
      {/* The foot of the sidebar: the resource meter over the live-model card, both kept at the
          bottom of a tall window. */}
      {/* One column that may shrink below its content: a long GPU name truncates, it never widens the
          cards past the sidebar (a grid item's min-width is its content by default). */}
      <div className="mt-auto grid min-w-0 grid-cols-[minmax(0,1fr)] gap-2">
        <AppUpdateCard />
        <ResourceMeter />
        <LiveCard />
      </div>
      <FootRow />
    </aside>
  );
}
