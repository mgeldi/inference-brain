// The row under the page head: the filter chips with their counts on the left; the search, the
// sort and the cards-or-list choice on the right. In a narrow window the right group wraps under
// the chips instead of squeezing them, because a segment never truncates (DESIGN.md "Segmented control").
import { LayoutGrid, List, Search } from 'lucide-react';

import { Icon } from '../../components/ui/Icon';
import { Input } from '../../components/ui/Field';
import { Select, type SelectEntry } from '../../components/ui/Select';
import { SegmentedControl } from '../../components/ui/SegmentedControl';
import { TabsList, TabsTrigger } from '../../components/ui/Tabs';
import { useI18n } from '../../i18n/react';
import { SORTS, visibleFilters, type Counts, type Filter, type Sort } from './list';

type View = 'cards' | 'list';

interface ToolbarProps {
  readonly counts: Counts;
  readonly query: string;
  readonly sort: Sort;
  readonly view: View;
  readonly onQuery: (query: string) => void;
  readonly onSort: (sort: Sort) => void;
  readonly onView: (view: View) => void;
}

const FILTER_LABEL = {
  all: 'models.filter.all',
  ready: 'models.filter.ready',
  attention: 'models.filter.attention',
  archive: 'models.filter.archive',
} as const satisfies Record<Filter, string>;
const SORT_LABEL = {
  recommended: 'models.sort.recommended',
  fit: 'models.sort.fit',
  decode: 'models.sort.decode',
  prompt: 'models.sort.prompt',
  name: 'models.sort.name',
  size: 'models.sort.size',
  newest: 'models.sort.newest',
  oldest: 'models.sort.oldest',
} as const satisfies Record<Sort, string>;
/** The one line the menu shows under each order's name: what choosing it does to the list. */
const SORT_WHY = {
  recommended: 'models.sort.why.recommended',
  fit: 'models.sort.why.fit',
  decode: 'models.sort.why.decode',
  prompt: 'models.sort.why.prompt',
  name: 'models.sort.why.name',
  size: 'models.sort.why.size',
  newest: 'models.sort.why.newest',
  oldest: 'models.sort.why.oldest',
} as const satisfies Record<Sort, string>;

export function Toolbar({ counts, query, sort, view, onQuery, onSort, onView }: ToolbarProps) {
  const { t, dynamic } = useI18n();
  const sorts: readonly SelectEntry[] = SORTS.map((value) => ({
    value,
    label: dynamic(SORT_LABEL[value]),
    description: dynamic(SORT_WHY[value]),
  }));
  // The filter is the small segmented control (design-system.md): the track carries words that each
  // take their label's room — no equal-width stretch — and a muted count sits 6 px behind its word.
  // "Needs attention" and "Archive" stand only while they hold a row.
  return (
    <div className="mb-4 flex flex-wrap items-center gap-x-3 gap-y-2">
      <TabsList variant="segmented" aria-label={t('models.filter.label')}>
        {visibleFilters(counts).map((value) => (
          <TabsTrigger key={value} value={value} variant="segmented" className="inline-flex items-center gap-1.5" data-filter={value}>
            {dynamic(FILTER_LABEL[value])}
            <span className="text-xs font-normal text-fg-3 tabular-nums">{counts[value]}</span>
          </TabsTrigger>
        ))}
      </TabsList>
      <div className="ml-auto flex flex-wrap items-center justify-end gap-2">
        <div className="w-[208px] max-[959px]:w-[168px]">
          <Input
            type="text"
            role="searchbox"
            leading={Search}
            value={query}
            placeholder={t('models.find.placeholder')}
            aria-label={t('models.find.label')}
            autoComplete="off"
            spellCheck={false}
            dense
            onChange={(event) => {
              onQuery(event.target.value);
            }}
            onKeyDown={(event) => {
              if (event.key === 'Escape' && query !== '') {
                event.preventDefault();
                onQuery('');
              }
            }}
          />
        </div>
        <Select
          label={t('models.sort.label')}
          entries={sorts}
          value={sort}
          onValueChange={(next) => {
            const chosen = SORTS.find((candidate) => candidate === next);
            if (chosen !== undefined) onSort(chosen);
          }}
          size="sm"
          className="min-w-[160px]"
        />
        <SegmentedControl
          size="sm"
          label={t('models.view.label')}
          value={view}
          onValueChange={onView}
          options={[
            {
              value: 'cards',
              label: (
                <>
                  <Icon icon={LayoutGrid} size={14} />
                  <span className="sr-only">{t('models.view.cards')}</span>
                </>
              ),
            },
            {
              value: 'list',
              label: (
                <>
                  <Icon icon={List} size={14} />
                  <span className="sr-only">{t('models.view.list')}</span>
                </>
              ),
            },
          ]}
        />
      </div>
    </div>
  );
}
