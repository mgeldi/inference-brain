// The log card: the daemon's lines, newest first, with a source, a level (that level and above), a
// search and a Live switch. The view holds at most `LOG_CAP` lines however long it runs. While you
// read (the list is scrolled away from its top) it holds what is on screen and says how many lines
// came in meanwhile, so the text you are reading does not move under you. A daemon with no log read
// shows how to reach the files instead of an empty list.
import { FolderOpen, Search } from 'lucide-react';
import { memo, useMemo, useRef, useState } from 'react';

import { Button } from '../../components/ui/Button';
import { Card, CardHeader } from '../../components/ui/Card';
import { Input } from '../../components/ui/Field';
import { SegmentedControl } from '../../components/ui/SegmentedControl';
import { Switch } from '../../components/ui/Switch';
import { cn } from '../../lib/cn';
import { useI18n } from '../../i18n/react';
import type { LogLine } from '../../api/activity';
import { filterLog, sourcesOf, type LevelFilter } from './log';
import { clockSeconds } from './time';
import { useLogTail } from './useActivityData';

interface LogCardProps {
  readonly onOpenFolder: () => void;
  readonly onDiagnostics: () => void;
}

const LEVEL_CLASS: Readonly<Record<LogLine['level'], string>> = {
  info: 'text-fg-3',
  warn: 'text-warn-fg',
  error: 'text-bad-fg',
  unknown: 'text-fg-3',
};

/** The source segment that stands for every source (a source is never called this). */
const ALL_SOURCES = '*';

/** Scrolled further than this from the top, the list counts as being read. */
const READING_PX = 8;

/** One line of the log. It is memoised: the card renders with the page on every tick, its lines only when they change. */
const Row = memo(function Row({ line }: { readonly line: LogLine }) {
  const i18n = useI18n();
  const { t } = i18n;
  return (
    <div data-log-line={line.level} className="grid grid-cols-[76px_52px_92px_minmax(0,1fr)] gap-x-3 px-4 hover:bg-hover max-[699px]:grid-cols-[76px_52px_minmax(0,1fr)]">
      <time dateTime={new Date(line.t_ms).toISOString()} className="text-fg-3">
        {clockSeconds(i18n, line.t_ms)}
      </time>
      <span className={cn('font-medium', LEVEL_CLASS[line.level])}>
        {t(line.level === 'warn' ? 'activity.log.levelWarn' : line.level === 'error' ? 'activity.log.levelError' : 'activity.log.levelInfo')}
      </span>
      <span className="text-fg-3 max-[699px]:hidden [overflow-wrap:anywhere]">{line.source}</span>
      <span className="text-fg-2 [overflow-wrap:anywhere]">{line.message}</span>
    </div>
  );
});

/** The card. */
export function LogCard({ onOpenFolder, onDiagnostics }: LogCardProps) {
  const { t, tn } = useI18n();
  const [live, setLive] = useState(true);
  const [source, setSource] = useState<string | null>(null);
  const [level, setLevel] = useState<LevelFilter>('info');
  const [search, setSearch] = useState('');
  const [held, setHeld] = useState<number | null>(null);
  const scroller = useRef<HTMLDivElement | null>(null);
  const tail = useLogTail(live);
  const sources = useMemo(() => sourcesOf(tail.lines), [tail.lines]);
  // The source that was chosen and then stopped appearing is no filter any more.
  const activeSource = source !== null && sources.includes(source) ? source : null;

  const everything = useMemo(() => filterLog(tail.lines, { source: activeSource, level, search }), [tail.lines, activeSource, level, search]);
  const newestFirst = useMemo(() => {
    const shown = held === null ? everything : everything.filter((line) => line.id <= held);
    return [...shown].reverse();
  }, [everything, held]);
  const arrived = held === null ? 0 : everything.filter((line) => line.id > held).length;

  const onScroll = (): void => {
    const top = scroller.current?.scrollTop ?? 0;
    if (top > READING_PX) setHeld((before) => before ?? tail.lines.at(-1)?.id ?? null);
    else setHeld(null);
  };
  const catchUp = (): void => {
    setHeld(null);
    scroller.current?.scrollTo({ top: 0 });
  };

  return (
    <Card aria-labelledby="activity-log" className="overflow-hidden">
      <CardHeader
        level={2}
        title={<span id="activity-log">{t('activity.log.title')}</span>}
        meta={
          <>
            <Button variant="ghost" size="sm" icon={FolderOpen} onClick={onOpenFolder}>
              {t('activity.log.openFolder')}
            </Button>
            <Button variant="ghost" size="sm" onClick={onDiagnostics}>
              {t('activity.log.diagnostics')}
            </Button>
          </>
        }
      />
      {!tail.available ? (
        <p className="m-0 p-4 text-fg-3" data-log-unavailable>
          {t('activity.log.unavailable')}
        </p>
      ) : (
        <>
          <div className="flex flex-wrap items-center gap-x-3 gap-y-2 border-b border-line px-4 py-2">
            <SegmentedControl
              size="sm"
              label={t('activity.log.source')}
              value={activeSource ?? ALL_SOURCES}
              onValueChange={(next) => {
                setSource(next === ALL_SOURCES ? null : next);
              }}
              options={[{ value: ALL_SOURCES, label: t('activity.log.allSources') }, ...sources.map((name) => ({ value: name, label: name }))]}
            />
            <SegmentedControl
              size="sm"
              label={t('activity.log.level')}
              value={level}
              onValueChange={setLevel}
              options={[
                { value: 'info', label: t('activity.log.info') },
                { value: 'warn', label: t('activity.log.warn') },
                { value: 'error', label: t('activity.log.error') },
              ]}
            />
            <span className="ml-auto flex flex-wrap items-center gap-x-3 gap-y-2">
              <Input
                dense
                leading={Search}
                type="search"
                autoComplete="off"
                aria-label={t('activity.log.search')}
                placeholder={t('activity.log.searchHint')}
                value={search}
                onChange={(event) => {
                  setSearch(event.target.value);
                }}
                className="w-[200px]"
              />
              <Switch label={t('activity.log.live')} checked={live} onCheckedChange={setLive} className="text-xs text-fg-2" />
            </span>
          </div>
          <div className="relative">
            <div
              ref={scroller}
              role="log"
              aria-live="off"
              aria-label={t('activity.log.title')}
              // A scrolling region must be reachable by keyboard (WCAG 2.1.1); the log is one.
              // eslint-disable-next-line jsx-a11y/no-noninteractive-tabindex
              tabIndex={0}
              onScroll={onScroll}
              className="max-h-[300px] overflow-auto bg-field py-2 font-mono text-code focus-visible:outline-offset-[-2px]"
            >
              {newestFirst.length === 0 ? (
                <p className="m-0 px-4 py-2 font-sans text-sm text-fg-3" data-log-empty>
                  {t(tail.loaded ? 'activity.log.noMatch' : 'activity.log.loading')}
                </p>
              ) : (
                newestFirst.map((line) => <Row key={line.id} line={line} />)
              )}
            </div>
            {arrived > 0 ? (
              <Button variant="secondary" size="sm" className="absolute top-2 right-6 shadow-pop" onClick={catchUp}>
                {tn('activity.log.arrived', arrived)}
              </Button>
            ) : null}
          </div>
        </>
      )}
    </Card>
  );
}
