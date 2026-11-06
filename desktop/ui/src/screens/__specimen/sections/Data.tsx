import { useState } from 'react';

import { LineChart, type ChartSeries } from '../../../components/charts/LineChart';
import { Sparkline } from '../../../components/charts/Sparkline';
import { FitBar } from '../../../components/domain/FitBar';
import { MemoryRail, type RailSegment } from '../../../components/domain/MemoryRail';
import { FitLabel } from '../../../components/state/FitLabel';
import { Verdict } from '../../../components/state/Verdict';
import { Card, CardBody, CardHeader } from '../../../components/ui/Card';
import { Progress } from '../../../components/ui/Progress';
import { Tabs, TabsContent, TabsList, TabsTrigger } from '../../../components/ui/Tabs';
import { cn } from '../../../lib/cn';
import { MIDDLE_DOT, SPACE } from '../../../lib/symbols';
import { DATA } from '../docs';
import { fill } from '../format';
import { Cap, Cols, Section, Stage, Sub } from '../layout';
import { DECODE_HISTORY, LITERAL, SLOT_HISTORY, SPARK_RISING, SPARK_SETTLED } from '../sample';
import { useCopy, useNumber } from '../SpecimenContext';
import { sectionOf } from './sectionOf';

type Range = 'five' | 'hour' | 'day';

const SERIES_SWATCH = ['bg-series-1', 'bg-series-2', 'bg-series-3', 'bg-series-4', 'bg-series-5'] as const;
const MEMORY_SWATCH = {
  weights: 'bg-mem-weights',
  cache: 'bg-mem-cache',
  engine: 'bg-mem-engine',
  other: 'bg-mem-other',
  offload: 'bg-mem-offload',
  over: 'bg-mem-over',
} as const;

function useChartFacts() {
  const c = useCopy();
  const n = useNumber();
  const current = DECODE_HISTORY.at(-1) ?? 0;
  const average = DECODE_HISTORY.reduce((sum, value) => sum + value, 0) / DECODE_HISTORY.length;
  const peak = Math.max(...DECODE_HISTORY);
  return {
    current,
    average,
    peak,
    summary: fill(c.chart.summary, { current: n(Math.round(current)), average: n(average, 1), peak: n(peak, 1) }),
  };
}

function LiveChartCard() {
  const c = useCopy();
  const n = useNumber();
  const facts = useChartFacts();
  const [range, setRange] = useState<Range>('five');
  const series: readonly ChartSeries[] = [{ id: 'decode', label: c.chart.decodeSpeed, values: DECODE_HISTORY }];
  const startLabel = range === 'five' ? c.chart.fiveMinAgo : range === 'hour' ? c.chart.hourAgo : c.chart.dayAgo;
  return (
    <Card>
      <Tabs
        value={range}
        onValueChange={(next) => {
          if (next === 'five' || next === 'hour' || next === 'day') setRange(next);
        }}
      >
        <CardHeader
          title={c.chart.decodeSpeed}
          meta={
            <TabsList variant="segmented" aria-label={c.chart.range}>
              <TabsTrigger variant="segmented" value="five">
                {c.chart.fiveMin}
              </TabsTrigger>
              <TabsTrigger variant="segmented" value="hour">
                {c.chart.oneHour}
              </TabsTrigger>
              <TabsTrigger variant="segmented" value="day">
                {c.chart.oneDay}
              </TabsTrigger>
            </TabsList>
          }
        />
        <CardBody>
          <div className="flex items-baseline gap-2">
            <b className="text-display leading-[48px] font-medium tabular-nums">{n(Math.round(facts.current))}</b>
            <span className="text-fg-2">{c.type.tokensPerSecond}</span>
          </div>
          <div className="mt-1 flex flex-wrap gap-4 text-fg-3 [&_b]:font-medium [&_b]:text-fg-2 [&_b]:tabular-nums">
            <span>
              {c.chart.average} <b>{n(facts.average, 1)}</b>
            </span>
            <span>
              {c.chart.peak} <b>{n(facts.peak, 1)}</b>
            </span>
            <span>
              {c.chart.requests} <b>{n(14)}</b>
            </span>
          </div>
          {(['five', 'hour', 'day'] as const).map((value) => (
            <TabsContent key={value} value={value} className="mt-4">
              <LineChart
                series={series}
                summary={facts.summary}
                startLabel={startLabel}
                endLabel={c.chart.now}
                formatValue={(value_) => n(value_)}
                tooltip={(index) => (
                  <>
                    <b>{n(DECODE_HISTORY[index] ?? 0, 1)}</b>
                    {SPACE}
                    {c.chart.unit}
                    {SPACE}
                    <span className="text-fg-3">{fill(c.chart.ago, { time: n(Math.round((DECODE_HISTORY.length - 1 - index) * 2)) })}</span>
                  </>
                )}
                empty={c.chart.noRequests}
                table={{
                  showTable: c.chart.showTable,
                  showChart: c.chart.showChart,
                  timeHeader: c.chart.time,
                  rowLabel: (index) => fill(c.chart.ago, { time: n(Math.round((DECODE_HISTORY.length - 1 - index) * 2)) }),
                }}
              />
            </TabsContent>
          ))}
        </CardBody>
      </Tabs>
    </Card>
  );
}

function memorySegments(c: ReturnType<typeof useCopy>, n: (v: number, d?: number) => string): readonly RailSegment[] {
  return [
    { kind: 'weights', amount: 21.4, label: c.memory.weights, valueText: n(21.4, 1) },
    { kind: 'cache', amount: 4.1, label: c.memory.cache, valueText: n(4.1, 1) },
    { kind: 'engine', amount: 1.3, label: c.memory.engine, valueText: n(1.3, 1) },
    { kind: 'other', amount: 0.6, label: c.memory.other, valueText: n(0.6, 1) },
  ];
}

function ResourcesCard() {
  const c = useCopy();
  const n = useNumber();
  return (
    <Card>
      <CardHeader title={c.memory.resources} meta="RTX 5090" />
      <CardBody className="grid gap-5">
        <MemoryRail
          pool={c.memory.gpuMemory}
          used={n(27.4, 1)}
          capacityText={fill(c.memory.ofCapacity, { capacity: n(32) })}
          capacity={32}
          segments={memorySegments(c, n)}
          summary={fill(c.memory.railSummary, { used: n(27.4, 1), capacity: n(32) })}
        />
        <div aria-hidden="true" className="h-px bg-line" />
        <MemoryRail
          pool={c.memory.systemMemory}
          used={n(41.2, 1)}
          capacityText={fill(c.memory.ofCapacity, { capacity: n(92) })}
          capacity={92}
          legend={false}
          segments={[
            { kind: 'engine', amount: 2.1, label: c.memory.engine, valueText: n(2.1, 1) },
            { kind: 'other', amount: 39.1, label: c.memory.other, valueText: n(39.1, 1) },
          ]}
          summary={fill(c.memory.railSummary, { used: n(41.2, 1), capacity: n(92) })}
        />
        <MemoryRail
          pool={c.memory.contextInUse}
          used="18.4K"
          capacityText={c.memory.ofTokens}
          capacity={200}
          legend={false}
          segments={[{ kind: 'cache', amount: 18.4, label: c.memory.cache, valueText: '18.4K' }]}
          summary={fill(c.memory.railSummary, { used: '18.4K', capacity: '200K' })}
        />
      </CardBody>
    </Card>
  );
}

function SeveralSeries() {
  const c = useCopy();
  const n = useNumber();
  const series: readonly ChartSeries[] = SLOT_HISTORY.map((values, index) => ({
    id: `slot-${String(index + 1)}`,
    label: fill(c.chart.slot, { n: String(index + 1) }),
    values,
  }));
  return (
    <Card>
      <CardHeader title={c.chart.severalSeries} meta={c.chart.seriesMeta} />
      <CardBody>
        <ul className="m-0 mb-2.5 flex list-none flex-wrap gap-4 p-0 text-xs text-fg-2">
          {series.map((entry, index) => (
            <li key={entry.id} className="inline-flex items-center gap-1.5">
              <i aria-hidden="true" className={cn('block h-0.5 w-3 rounded-[1px]', SERIES_SWATCH[index])} />
              {entry.label}{' '}
              <b className="font-medium text-fg tabular-nums">{n(Math.round(entry.values.at(-1) ?? 0))}</b>
            </li>
          ))}
          <li className="text-fg-3">{c.chart.tokNow}</li>
        </ul>
        <LineChart
          series={series}
          height={168}
          summary={c.chart.slotsSummary}
          startLabel={c.chart.tenMinAgo}
          endLabel={c.chart.now}
          formatValue={(value) => n(value)}
          tooltip={(index) => (
            <b>{n(series[0]?.values[index] ?? 0, 1)}</b>
          )}
          empty={c.chart.noRequests}
          table={{
            showTable: c.chart.showTable,
            showChart: c.chart.showChart,
            timeHeader: c.chart.time,
            rowLabel: (index) => fill(c.chart.ago, { time: n(Math.round((59 - index) * 10)) }),
          }}
        />
        <Cap>{DATA.seriesCaption}</Cap>
      </CardBody>
    </Card>
  );
}

export function Data() {
  const c = useCopy();
  const n = useNumber();
  const section = sectionOf('dataviz');
  return (
    <Section {...section}>
      <Sub first title={DATA.liveTitle} note={DATA.liveNote} />
      <div className="grid items-start gap-5 [grid-template-columns:minmax(0,1fr)_var(--ib-rail-w)] max-[1099px]:grid-cols-1">
        <LiveChartCard />
        <ResourcesCard />
      </div>
      <Cols n={3} className="mt-5">
        <Card>
          <CardHeader title={c.chart.emptyChart} />
          <CardBody>
            <LineChart
              series={[{ id: 'decode', label: c.chart.decodeSpeed, values: [] }]}
              height={150}
              emptyAxisMax={150}
              summary={c.chart.emptySummary}
              startLabel={c.chart.fiveMinAgo}
              endLabel={c.chart.now}
              formatValue={(value) => n(value)}
              tooltip={() => null}
              empty={c.chart.noRequests}
              table={{ showTable: c.chart.showTable, showChart: c.chart.showChart, timeHeader: c.chart.time, rowLabel: () => '' }}
            />
            <Cap>{DATA.emptyCaption}</Cap>
          </CardBody>
        </Card>
        <Card>
          <CardHeader title={c.chart.sparkline} />
          <CardBody>
            <div className="flex items-center gap-2.5">
              <b className="font-medium tabular-nums">{n(118)}</b>
              <span className="text-fg-3">{c.chart.unit}</span>
              <Sparkline values={SPARK_RISING} />
            </div>
            <div className="mt-2.5 flex items-center gap-2.5">
              <b className="font-medium tabular-nums">{n(96)}</b>
              <span className="text-fg-3">{c.chart.unit}</span>
              <Sparkline values={SPARK_SETTLED} />
            </div>
            <Cap>{DATA.sparkCaption}</Cap>
          </CardBody>
        </Card>
        <Card>
          <CardHeader title={c.chart.downloadProgress} />
          <CardBody>
            <div className="mb-2 flex items-baseline justify-between gap-3">
              <span className="text-fg-2">{LITERAL.devstral}</span>
              <span className="whitespace-nowrap text-fg-3">
                <b className="font-medium text-fg tabular-nums">{c.fact.thirtyEight}</b> {MIDDLE_DOT} {fill(c.chart.downloadSize, { done: n(6.4, 1), total: n(16.8, 1) })}
              </span>
            </div>
            <Progress value={38} label={c.chart.downloadProgress} />
            <Cap>{DATA.progressCaption}</Cap>
          </CardBody>
        </Card>
      </Cols>
      <Cols className="mt-5">
        <SeveralSeries />
        <Card>
          <CardHeader title={DATA.paletteTitle} meta={DATA.paletteMeta} />
          <CardBody>
            <div className="grid h-7 grid-cols-5 gap-0.5 overflow-hidden rounded-sm" aria-hidden="true">
              {SERIES_SWATCH.map((swatch) => (
                <i key={swatch} className={swatch} />
              ))}
            </div>
            <div className="mt-1.5 grid grid-cols-5 gap-0.5 text-xs text-fg-3">
              {DATA.paletteNames.map((name) => (
                <span key={name}>{name}</span>
              ))}
            </div>
            <Cap>{DATA.paletteCaption}</Cap>
            <Sub title={DATA.memoryColoursTitle} />
            <ul className="m-0 grid list-none grid-cols-2 gap-x-5 gap-y-1 p-0 text-xs text-fg-2">
              {DATA.memoryColours.map(([kind, label, token]) => (
                <li key={token} className="flex items-center gap-2">
                  <span
                    aria-hidden="true"
                    className={cn('size-2 flex-none rounded-[2px]', MEMORY_SWATCH[kind])}
                  />
                  {label}
                  <span className="ml-auto text-fg">{token}</span>
                </li>
              ))}
            </ul>
          </CardBody>
        </Card>
      </Cols>
      <Sub title={DATA.railTitle} note={DATA.railNote} />
      <Cols n={3}>
        <Stage onPanel>
          <MemoryRail
            pool={c.memory.gpu32}
            used={n(27.5, 1)}
            capacityText={c.memory.gb}
            capacity={32}
            legend={false}
            segments={[
              { kind: 'weights', amount: 21.4, label: c.memory.weights, valueText: '' },
              { kind: 'cache', amount: 4.2, label: c.memory.cache, valueText: '' },
              { kind: 'engine', amount: 1.9, label: c.memory.engine, valueText: '' },
              { kind: 'other', amount: 0.6, label: c.memory.other, valueText: '' },
            ]}
            summary={fill(c.memory.railSummary, { used: n(27.5, 1), capacity: n(32) })}
          />
          <Verdict className="mt-3.5" state="ready" statement={c.verdict.fits} meta={fill(c.verdict.toSpare, { gb: n(3.9, 1) })} />
        </Stage>
        <Stage onPanel>
          <MemoryRail
            pool={c.memory.gpu32}
            used={n(31.2, 1)}
            capacityText={c.memory.gb}
            capacity={32}
            legend={false}
            segments={[
              { kind: 'weights', amount: 17.5, label: c.memory.weights, valueText: '' },
              { kind: 'cache', amount: 11, label: c.memory.cache, valueText: '' },
              { kind: 'engine', amount: 2.1, label: c.memory.engine, valueText: '' },
              { kind: 'other', amount: 0.6, label: c.memory.other, valueText: '' },
            ]}
            summary={fill(c.memory.railSummary, { used: n(31.2, 1), capacity: n(32) })}
          />
          <MemoryRail
            className="mt-3"
            pool={c.memory.system92}
            used={n(3.9, 1)}
            capacityText={c.memory.gb}
            capacity={92}
            legend={false}
            segments={[
              { kind: 'weights', amount: 3.9, label: c.memory.weights, valueText: '' },
              { kind: 'other', amount: 39.1, label: c.memory.other, valueText: '' },
            ]}
            summary={fill(c.memory.railSummary, { used: n(3.9, 1), capacity: n(92) })}
          />
          <Verdict className="mt-3.5" state="half" statement={c.verdict.partly} meta={fill(c.verdict.slower, { gb: n(3.9, 1) })} />
        </Stage>
        <Stage onPanel>
          <MemoryRail
            pool={c.memory.gpu32}
            used={n(33.1, 1)}
            capacityText={c.memory.gb}
            capacity={32}
            legend={false}
            segments={[
              { kind: 'weights', amount: 21.4, label: c.memory.weights, valueText: '' },
              { kind: 'cache', amount: 8.6, label: c.memory.cache, valueText: '' },
              { kind: 'engine', amount: 1.9, label: c.memory.engine, valueText: '' },
              { kind: 'over', amount: 1.2, label: c.memory.over, valueText: '' },
            ]}
            summary={fill(c.memory.railSummary, { used: n(33.1, 1), capacity: n(32) })}
          />
          <Verdict className="mt-3.5" state="failed" statement={c.verdict.noFit} meta={fill(c.verdict.over, { gb: n(1.1, 1) })} />
        </Stage>
      </Cols>
      <Sub title={DATA.fitTitle} note={DATA.fitNote} />
      <Stage className="grid items-center gap-x-5 gap-y-3.5 [grid-template-columns:minmax(0,200px)_minmax(0,1fr)_auto] max-[639px]:[grid-template-columns:1fr]">
        {[
          { name: 'Gemma 4 27B', gpu: 22.1, ram: 0, tone: 'good', label: c.fit.fitsGpu },
          { name: 'Llama 4 Scout 17B-16E', gpu: 14, ram: 56, tone: 'half', label: c.fit.usesRam },
          { name: 'GLM-5.3 Flash', gpu: 30, ram: 76, tone: 'tight', label: c.fit.tight },
          { name: 'gpt-oss 120B', gpu: 32, ram: 36, tone: 'no', label: c.fit.tooBigVllm, over: true },
        ].map((row) => (
          <FitRow key={row.name} {...row} />
        ))}
      </Stage>
    </Section>
  );
}

function FitRow({ name, gpu, ram, tone, label, over = false }: { readonly name: string; readonly gpu: number; readonly ram: number; readonly tone: string; readonly label: string; readonly over?: boolean }) {
  const c = useCopy();
  const n = useNumber();
  return (
    <>
      <span className="truncate text-fg-2">{name}</span>
      <FitBar
        gpuGb={gpu}
        ramGb={ram}
        doesNotFit={over}
        label={fill(c.fit.barLabel, { gpu: n(gpu, 1), ram: n(ram, 1) })}
      />
      <FitLabel tone={tone === 'good' || tone === 'half' || tone === 'tight' || tone === 'no' ? tone : 'good'} label={label} />
    </>
  );
}

