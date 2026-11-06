import { Activity, ChevronDown, CircleCheck, Eye, House, Layers, MemoryStick, Monitor, Package, PanelLeft, ScrollText, Search, SlidersHorizontal, Sun } from 'lucide-react';
import type { LucideIcon } from 'lucide-react';
import type { ReactNode } from 'react';
import { useEffect, useState } from 'react';

import { SLASH_SEPARATOR } from '../../lib/symbols';
import { LiveModelCard } from '../../components/domain/LiveModelCard';
import { InkMark } from '../../components/ui/InkMark';
import { Icon } from '../../components/ui/Icon';
import { Kbd, PlainPill } from '../../components/ui/Tag';
import { SegmentedControl } from '../../components/ui/SegmentedControl';
import { BRAND_NAME } from '../../app/brand';
import { PAGE, SECTIONS } from './docs';
import { useCopy } from './SpecimenContext';

const NAV: readonly { readonly id: string; readonly icon: LucideIcon }[] = [
  { id: 'principles', icon: House },
  { id: 'colour', icon: Sun },
  { id: 'type', icon: ScrollText },
  { id: 'space', icon: PanelLeft },
  { id: 'motion', icon: Activity },
  { id: 'icons', icon: Package },
  { id: 'states', icon: CircleCheck },
  { id: 'dataviz', icon: MemoryStick },
  { id: 'controls', icon: SlidersHorizontal },
  { id: 'content', icon: Layers },
  { id: 'overlays', icon: PanelLeft },
  { id: 'layout', icon: Monitor },
  { id: 'a11y', icon: Eye },
];

const NAV_ITEM =
  'flex h-(--ib-row-nav) w-full items-center gap-2.5 rounded-md px-2.5 text-left font-medium text-fg-2 transition-colors duration-(--ib-duration-fast) hover:bg-hover hover:text-fg aria-[current=true]:bg-surface-2 aria-[current=true]:text-fg aria-[current=true]:shadow-hi max-[959px]:w-10 max-[959px]:justify-center max-[959px]:px-0';

function scrollTo(id: string): void {
  document.getElementById(id)?.scrollIntoView({ block: 'start' });
}

function Sidebar() {
  const c = useCopy();
  const [current, setCurrent] = useState('principles');
  const labels = new Map(SECTIONS.map((section) => [section.id, section.title]));
  const label = (id: string): string => {
    if (id === 'space') return c.nav.space;
    if (id === 'dataviz') return c.nav.data;
    return labels.get(id) ?? id;
  };
  const items = (ids: readonly string[]) =>
    NAV.filter((entry) => ids.includes(entry.id)).map((entry) => (
      <button
        key={entry.id}
        type="button"
        aria-current={current === entry.id ? true : undefined}
        aria-label={label(entry.id)}
        onClick={() => {
          setCurrent(entry.id);
          scrollTo(entry.id);
        }}
        className={NAV_ITEM}
      >
        <Icon icon={entry.icon} />
        <span className="max-[959px]:hidden">{label(entry.id)}</span>
      </button>
    ));
  return (
    <aside
      aria-label={c.nav.sections}
      className="sticky top-0 flex h-screen flex-col px-2.5 pt-2.5 pb-3 max-[959px]:items-center max-[959px]:px-2"
    >
      <div className="flex h-9 w-full items-center gap-2 rounded-md px-2 text-left max-[959px]:justify-center">
        <InkMark />
        <b className="font-semibold max-[959px]:sr-only">{BRAND_NAME}</b>
        <Icon icon={ChevronDown} size={14} className="ml-auto text-fg-3 max-[959px]:hidden" />
      </div>
      <div
        aria-hidden="true"
        className="mt-2 mb-3 flex h-(--ib-h-md) w-full items-center gap-2 rounded-md border border-line bg-surface pr-1.5 pl-2.5 text-xs whitespace-nowrap text-fg-3 shadow-hi max-[959px]:hidden"
      >
        <Icon icon={Search} />
        {c.nav.search}
        <Kbd className="ml-auto">{c.nav.searchKey}</Kbd>
      </div>
      <nav aria-label={c.nav.sections} className="flex w-full flex-col gap-px max-[959px]:items-center">
        {items(['principles', 'colour', 'type', 'space', 'motion', 'icons', 'states', 'dataviz'])}
        <div className="px-2.5 pt-4 pb-1.5 text-xs leading-4 font-medium text-fg-3 max-[959px]:hidden">{c.nav.components}</div>
        {items(['controls', 'content', 'overlays', 'layout', 'a11y'])}
      </nav>
      <LiveModelCard className="mt-auto" state="ready" name="Qwen 3.6 35B-A3B" detail={c.nav.liveDetail} />
    </aside>
  );
}

type ThemeChoice = 'dark' | 'light' | 'system';

function currentTheme(): ThemeChoice {
  const set = document.documentElement.dataset.theme;
  return set === 'dark' || set === 'light' ? set : 'system';
}

function TopBar() {
  const c = useCopy();
  const [theme, setTheme] = useState<ThemeChoice>(currentTheme);
  useEffect(() => {
    if (theme === 'system') delete document.documentElement.dataset.theme;
    else document.documentElement.dataset.theme = theme;
  }, [theme]);
  const [parent, here] = PAGE.breadcrumb;
  return (
    <div className="sticky top-0 z-(--ib-z-sticky) flex h-(--ib-topbar-h) items-center gap-2.5 rounded-t-xl border-b border-line bg-panel pr-4 pl-5">
      <div className="flex min-w-0 items-center gap-2 font-medium text-fg-2">
        <Icon icon={Layers} />
        <span className="max-[639px]:hidden">{parent}</span>
        <span className="text-fg-3 max-[639px]:hidden">{SLASH_SEPARATOR}</span>
        <b className="font-medium text-fg">{here}</b>
      </div>
      <div className="ml-auto flex items-center gap-2">
        <PlainPill title={c.nav.sampleDataTitle} className="max-[639px]:hidden">
          {c.nav.sampleData}
        </PlainPill>
        <SegmentedControl<ThemeChoice>
          label={c.nav.theme}
          size="sm"
          value={theme}
          onValueChange={setTheme}
          options={[
            { value: 'dark', label: c.nav.dark },
            { value: 'light', label: c.nav.light },
            { value: 'system', label: c.nav.system },
          ]}
        />
      </div>
    </div>
  );
}

/** The page chrome of the specimen: the sidebar as its table of contents, and the inset panel with the top bar. */
export function Frame({ children }: { readonly children: ReactNode }) {
  return (
    <div className="grid min-h-screen grid-cols-[var(--ib-sidebar-w)_minmax(0,1fr)]">
      <Sidebar />
      <main className="m-(--ib-panel-inset) ml-0 min-w-0 rounded-xl border border-line bg-panel">
        <TopBar />
        <div className="mx-auto max-w-(--ib-content-max) px-(--ib-content-pad-x) pt-(--ib-content-pad-top) pb-16">{children}</div>
      </main>
    </div>
  );
}
