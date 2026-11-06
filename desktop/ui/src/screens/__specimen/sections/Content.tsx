import { ArrowLeftRight, ArrowRight, Download, Ellipsis, Info, Moon, RefreshCw, ScrollText } from 'lucide-react';
import { useState } from 'react';

import { CounterRow } from '../../../components/domain/CounterRow';
import { CommandPreview, type CommandPart } from '../../../components/domain/CommandPreview';
import { KeyValueRow } from '../../../components/domain/KeyValueRow';
import { ModelCard } from '../../../components/domain/ModelCard';
import { ModelRow, type ModelRowData } from '../../../components/domain/ModelRow';
import { LockedOption, OptionCard, OptionGroup } from '../../../components/domain/OptionCard';
import { PrecedenceLadder } from '../../../components/domain/PrecedenceLadder';
import { ReasonBlock } from '../../../components/domain/ReasonBlock';
import { TokenField } from '../../../components/domain/TokenField';
import { CopyRow } from '../../../components/domain/CopyRow';
import { EngineBadge } from '../../../components/state/EngineBadge';
import { StateGlyph } from '../../../components/state/StateGlyph';
import { StateLine } from '../../../components/state/StateLine';
import { StatusPill } from '../../../components/state/StatusPill';
import { Button, IconButton } from '../../../components/ui/Button';
import { Card, CardBody, CardHeader } from '../../../components/ui/Card';
import { Icon } from '../../../components/ui/Icon';
import { Input } from '../../../components/ui/Field';
import { Progress } from '../../../components/ui/Progress';
import { Skeleton } from '../../../components/ui/Skeleton';
import { Columns, GroupRow, HeadCell, Table, TableFooter, TableFrame } from '../../../components/ui/Table';
import { Kbd, OverrideBadge, PlainPill, Tag } from '../../../components/ui/Tag';
import { ARROW_DOWN, ARROW_UP, MIDDLE_DOT } from '../../../lib/symbols';
import { CONTENT } from '../docs';
import { fill } from '../format';
import { Cap, Cols, RowFlex, Section, Stage, Sub } from '../layout';
import { ENGINE, LITERAL, MODEL, ROWS, TOKEN_CANARY, TOKEN_MASK, type SampleRow } from '../sample';
import { useCopy, useNumber } from '../SpecimenContext';
import { sectionOf } from './sectionOf';

const copyAction = (): Promise<void> => Promise.resolve();

function PageHeads() {
  const c = useCopy();
  return (
    <>
      <Sub title={CONTENT.headTitle} note={CONTENT.headNote} />
      <Stage onPanel>
        <div className="flex flex-wrap items-start gap-4">
          <div className="min-w-0">
            <h3 className="m-0 text-xl font-semibold">{MODEL.name}</h3>
            <StateLine className="mt-1" state="ready" label={c.state.ready} facts={[c.fact.engine, c.fact.uptime, c.fact.cacheWarm]} />
          </div>
          <div className="ml-auto flex items-center gap-1.5 pt-0.5">
            <Button icon={ArrowLeftRight}>{c.btn.switchModel}</Button>
            <Button variant="ghost" icon={Moon}>
              {c.btn.sleep}
            </Button>
            <IconButton icon={Ellipsis} label={c.btn.moreActions} />
          </div>
        </div>
        <div aria-hidden="true" className="my-5 h-px bg-line" />
        <div className="flex flex-wrap items-start gap-4">
          <div className="min-w-0">
            <h3 className="m-0 text-xl font-semibold">{MODEL.name}</h3>
            <StateLine className="mt-1" state="failed" label={c.state.failedToStart} facts={[c.fact.oomDetail]} />
          </div>
          <div className="ml-auto flex items-center gap-1.5 pt-0.5">
            <Button variant="primary" icon={RefreshCw}>
              {c.btn.retry128}
            </Button>
            <Button icon={ScrollText}>{c.btn.viewLog}</Button>
          </div>
        </div>
      </Stage>
    </>
  );
}

function ConnectCards() {
  const c = useCopy();
  return (
    <>
      <Sub title={CONTENT.connectTitle} note={CONTENT.connectNote} />
      <Cols>
        <Card aria-label={c.connect.title}>
          <CardHeader title={c.connect.title} meta={c.connect.api} />
          <div>
            <KeyValueRow label={c.connect.address} value={MODEL.address} copyLabel={c.connect.copyAddress} copiedLabel={c.btn.copied} onCopy={copyAction} />
            <KeyValueRow label={c.connect.model} value={MODEL.id} copyLabel={c.connect.copyModel} copiedLabel={c.btn.copied} onCopy={copyAction} />
            <TokenField
              label={c.connect.token}
              mask={TOKEN_MASK}
              onReveal={() => Promise.resolve(TOKEN_CANARY)}
              onCopy={copyAction}
              showLabel={c.connect.showToken}
              hideLabel={c.connect.hideToken}
              copyLabel={c.connect.copyToken}
              copiedLabel={c.btn.copied}
            />
          </div>
        </Card>
        <Card aria-label={c.connect.titleNotServing}>
          <CardHeader title={c.connect.title} meta={c.connect.notServing} />
          <div>
            <KeyValueRow label={c.connect.address} value={MODEL.address} dim copyLabel={c.connect.copyAddress} copiedLabel={c.btn.copied} onCopy={copyAction} />
            <KeyValueRow label={c.connect.model} value={MODEL.id} dim copyLabel={c.connect.copyModel} copiedLabel={c.btn.copied} onCopy={copyAction} />
            <TokenField
              dim
              label={c.connect.token}
              mask={TOKEN_MASK}
              onReveal={() => Promise.resolve(TOKEN_CANARY)}
              onCopy={copyAction}
              showLabel={c.connect.showToken}
              hideLabel={c.connect.hideToken}
              copyLabel={c.connect.copyToken}
              copiedLabel={c.btn.copied}
            />
            <div className="grid grid-cols-[minmax(0,1fr)_auto] gap-2 rounded-b-[11px] border-t border-line bg-[color-mix(in_srgb,var(--ib-panel)_60%,var(--ib-surface))] py-3 pr-3 pl-4">
              <Input defaultValue={c.connect.testMessage} aria-label={c.connect.testMessageLabel} />
              <Button icon={ArrowRight} disabled>
                {c.btn.sendTest}
              </Button>
              <span className="col-span-full text-fg-3">{c.connect.testNote}</span>
            </div>
          </div>
        </Card>
      </Cols>
      <Cap>{CONTENT.connectCaption}</Cap>
    </>
  );
}

function Tags() {
  const c = useCopy();
  const rows = CONTENT.tagsRows;
  return (
    <>
      <Sub title={CONTENT.tagsTitle} />
      <Stage>
        <div className="grid items-center gap-x-4 gap-y-3 [grid-template-columns:120px_minmax(0,1fr)] max-[639px]:[grid-template-columns:1fr]">
          <span className="text-xs text-fg-3">{rows[0]}</span>
          <RowFlex className="gap-1.5">
            <Tag>{MODEL.quant}</Tag>
            <Tag>{LITERAL.size}</Tag>
            <Tag>{c.tag.moe}</Tag>
            <Tag>{c.tag.context200}</Tag>
          </RowFlex>
          <span className="text-xs text-fg-3">{rows[1]}</span>
          <RowFlex className="gap-1.5">
            <EngineBadge label={c.fact.engine} />
            <EngineBadge label={ENGINE.vllmVersion} />
            <EngineBadge state="update" label={ENGINE.ninfer} updateLabel={c.tag.updateAvailable} />
            <EngineBadge state="missing" label={c.tag.notInstalled} />
            <EngineBadge state="broken" label={c.tag.needsRepair} />
          </RowFlex>
          <span className="text-xs text-fg-3">{rows[2]}</span>
          <RowFlex className="gap-1.5">
            <StatusPill state="ready" label={c.state.ready} />
            <StatusPill state="loading" label={c.state.loading} />
            <StatusPill state="sleeping" label={c.state.sleeping} />
            <StatusPill state="failed" label={c.state.failed} />
            <PlainPill>{c.nav.sampleData}</PlainPill>
            <span className="inline-flex items-center gap-1 text-xs text-fg-3">
              {c.tag.estimate}
              <Icon icon={Info} size={14} />
            </span>
          </RowFlex>
          <span className="text-xs text-fg-3">{rows[3]}</span>
          <RowFlex>
            <OverrideBadge>{c.slider.overridden}</OverrideBadge>
            <Kbd>{c.nav.searchKey}</Kbd>
            <Kbd>{c.keys.g}</Kbd>
            <Kbd>{c.keys.h}</Kbd>
            <Kbd>{c.keys.esc}</Kbd>
            <Kbd>{ARROW_UP}</Kbd>
            <Kbd>{ARROW_DOWN}</Kbd>
            <Kbd>{c.keys.enter}</Kbd>
          </RowFlex>
        </div>
        <Cap>{CONTENT.tagsCaption}</Cap>
      </Stage>
    </>
  );
}

function CardStates() {
  const c = useCopy();
  const events = [
    { state: 'ready', title: c.event.ready, detail: c.event.readyDetail, time: c.event.twoMin },
    { state: 'restoring', title: c.event.cache, detail: c.event.cacheDetail, time: c.event.twoMin },
    { state: 'lent', title: c.event.returned, detail: c.event.returnedDetail, time: c.event.sixMin },
    { state: 'failed', title: c.event.failed, detail: c.state.oomShort, time: c.event.fortyFourMin },
  ] as const;
  return (
    <>
      <Sub title={CONTENT.cardsTitle} note={CONTENT.cardsNote} />
      <Cols n={3}>
        <Card>
          <CardHeader
            title={c.event.recent}
            meta={
              <Button variant="ghost" size="sm">
                {c.btn.viewAll}
              </Button>
            }
          />
          <div>
            {events.map((event) => (
              <div key={event.title} className="grid grid-cols-[16px_minmax(0,1fr)_auto] items-start gap-2.5 border-t border-line px-4 py-2.5 first:border-t-0">
                <StateGlyph name={event.state} className="mt-0.5" />
                <div>
                  <div>{event.title}</div>
                  <div className="text-xs leading-[18px] text-fg-3">{event.detail}</div>
                </div>
                <time className="text-xs text-fg-3 tabular-nums">{event.time}</time>
              </div>
            ))}
          </div>
        </Card>
        <Card aria-busy="true">
          <CardHeader title={c.memory.resources} meta="RTX 5090" />
          <CardBody className="grid gap-3">
            <div className="flex justify-between">
              <Skeleton className="h-3 w-[90px]" />
              <Skeleton className="h-3 w-[60px]" />
            </div>
            <Skeleton className="h-2 rounded-[4px]" />
            <Skeleton className="h-2.5 w-[70%]" />
            <Skeleton className="h-2.5 w-[55%]" />
            <Skeleton className="h-2.5 w-[62%]" />
          </CardBody>
        </Card>
        <Card>
          <CardHeader title={c.event.recent} />
          <div className="grid grid-cols-[16px_minmax(0,1fr)] items-start gap-2.5 px-4 py-2.5">
            <StateGlyph name="none" className="mt-0.5" />
            <div>
              <div>{c.event.nothing}</div>
              <div className="text-xs leading-[18px] text-fg-3">{c.event.nothingDetail}</div>
            </div>
          </div>
        </Card>
      </Cols>
    </>
  );
}

const ROW_COLUMNS = ['30%', '110px', '84px', '92px', '22%', '72px', '176px'] as const;

function rowData(row: SampleRow, c: ReturnType<typeof useCopy>, n: (v: number, d?: number) => string): ModelRowData {
  const secondary =
    row.state === 'dl'
      ? `${row.secondary} ${MIDDLE_DOT} ${c.fact.thirtyEight}`
      : row.state === 'failed'
        ? `${row.secondary} ${MIDDLE_DOT} ${c.row.lastFailed}`
        : row.id === 'glm'
          ? `${c.row.local} ${MIDDLE_DOT} Orca IQ2_S`
          : row.secondary;
  const verdictLabel = { good: c.fit.fitsGpu, half: c.fit.usesRam, tight: c.fit.tight, no: c.fit.tooBigVllm }[row.fit];
  return {
    id: row.id,
    state: row.state === 'stopped' ? 'stopped' : row.state,
    name: row.name,
    secondary,
    quant: row.quant,
    sizeText: fill(c.memory.sizeGb, { gb: n(row.sizeGb, Number.isInteger(row.sizeGb) ? 0 : 1) }),
    engine: row.engine,
    fit: { gpuGb: row.gpuGb, ramGb: row.ramGb, doesNotFit: row.over, label: fill(c.fit.barLabel, { gpu: n(row.gpuGb, 1), ram: n(row.ramGb, 1) }) },
    contextText: row.context,
    verdict: { tone: row.fit, label: verdictLabel },
    progress: row.progress,
  };
}

function ModelRows() {
  const c = useCopy();
  const n = useNumber();
  const [selected, setSelected] = useState('scout');
  const groups = [
    { key: 'loaded', label: c.row.loaded },
    { key: 'onPc', label: c.row.onPc },
    { key: 'downloading', label: c.row.downloading },
  ] as const;
  const [name, quant, size, engine, memory, context, fit] = c.row.heads;
  return (
    <>
      <Sub title={CONTENT.rowsTitle} note={CONTENT.rowsNote} />
      <TableFrame>
        <div className="overflow-x-auto">
          <Table className="min-w-[860px]" aria-label={c.row.tableLabel}>
            <Columns widths={ROW_COLUMNS} />
            <thead>
              <tr>
                <HeadCell>{name}</HeadCell>
                <HeadCell>{quant}</HeadCell>
                <HeadCell>{size}</HeadCell>
                <HeadCell>{engine}</HeadCell>
                <HeadCell>{memory}</HeadCell>
                <HeadCell>{context}</HeadCell>
                <HeadCell>{fit}</HeadCell>
              </tr>
            </thead>
            <tbody>
              {groups.map((group) => {
                const rows = ROWS.filter((row) => row.group === group.key);
                return [
                  <GroupRow key={group.key} label={group.label} count={n(rows.length)} columns={7} />,
                  ...rows.map((row) => (
                    <ModelRow
                      key={row.id}
                      model={rowData(row, c, n)}
                      selected={selected === row.id}
                      onSelect={setSelected}
                      forceState={row.id === 'gemma' ? 'hover' : row.id === 'glm' ? 'focus' : undefined}
                    />
                  )),
                ];
              })}
            </tbody>
          </Table>
        </div>
        <TableFooter>
          <span className="inline-flex items-center gap-1.5">
            <i className="block h-1.5 w-3.5 rounded-[2px] bg-mem-weights" aria-hidden="true" />
            {c.row.legendGpu}
          </span>
          <span className="inline-flex items-center gap-1.5">
            <i className="block h-1.5 w-3.5 rounded-[2px] bg-mem-offload" aria-hidden="true" />
            {c.row.legendRam}
          </span>
          <span className="inline-flex items-center gap-1.5">
            <i className="block h-1.5 w-3.5 rounded-[2px] bg-mem-over" aria-hidden="true" />
            {c.row.legendOver}
          </span>
          <span className="inline-flex items-center gap-1.5">
            <i className="block h-3 w-px bg-mem-mark" aria-hidden="true" />
            {c.row.legendMark}
          </span>
          <span className="ml-auto text-fg-3">{c.row.scaleNote}</span>
        </TableFooter>
      </TableFrame>
    </>
  );
}

function ModelCards() {
  const c = useCopy();
  const n = useNumber();
  return (
    <>
      <Sub title={CONTENT.cardTitle} note={CONTENT.cardNote} />
      <Cols n={3}>
        <ModelCard
          state="stopped"
          name="Gemma 4 27B"
          repo="unsloth/gemma-4-27b-it-GGUF"
          fit={{ gpuGb: 16.5, ramGb: 0, label: fill(c.fit.barLabel, { gpu: n(16.5, 1), ram: n(0, 1) }) }}
          verdict={{ tone: 'good', label: fill(c.fit.fitsSpare, { gb: n(11) }) }}
          sizeText={fill(c.memory.sizeGb, { gb: n(16.5, 1) })}
          tags={[LITERAL.quantMedium, c.tag.vision, ENGINE.llama]}
          action={
            <Button size="sm" icon={Download}>
              {c.btn.download}
            </Button>
          }
        />
        <ModelCard
          selected
          forceState="hover"
          state="dl"
          progress={38}
          name="Qwen3 Coder 30B-A3B"
          repo="unsloth/Qwen3-Coder-30B-A3B-Instruct-GGUF"
          fit={{ gpuGb: 17.7, ramGb: 0, label: fill(c.fit.barLabel, { gpu: n(17.7, 1), ram: n(0, 1) }) }}
          verdict={{ tone: 'good', label: fill(c.fit.fitsSpare, { gb: n(10) }) }}
          sizeText={fill(c.memory.sizeGb, { gb: n(17.7, 1) })}
          tags={[]}
          action={<StatusPill state="dl" label={c.state.downloading} progress={38} />}
          downloading={
            <>
              <div className="flex items-baseline justify-between gap-3">
                <span className="text-fg-2">{c.state.downloading}</span>
                <span className="whitespace-nowrap text-fg-3">
                  <b className="font-medium text-fg tabular-nums">{c.fact.thirtyEight}</b> {MIDDLE_DOT} {fill(c.chart.downloadSize, { done: n(6.7, 1), total: n(17.7, 1) })}
                </span>
              </div>
              <Progress value={38} label={c.state.downloading} />
            </>
          }
        />
        <ModelCard
          state="stopped"
          name="Qwen 3.6 235B-A22B"
          repo="unsloth/Qwen3.6-235B-A22B-GGUF"
          fit={{ gpuGb: 32, ramGb: 96, doesNotFit: true, label: fill(c.fit.barLabel, { gpu: n(32), ram: n(96) }) }}
          verdict={{ tone: 'no', label: fill(c.fit.tooBigPc, { gb: n(142) }) }}
          sizeText={fill(c.memory.sizeGb, { gb: n(142) })}
          tags={[LITERAL.quantMedium, ENGINE.llama]}
          action={
            <Button size="sm" icon={Download} disabled>
              {c.btn.download}
            </Button>
          }
        />
      </Cols>
    </>
  );
}

function Building() {
  const c = useCopy();
  const [option, setOption] = useState('lower');
  const [engine, setEngine] = useState('llama');
  const parts: readonly CommandPart[] = [
    { kind: 'program', text: 'llama-server' },
    { kind: 'plain', text: '-m Qwen3.6-35B-A3B-UD-Q4_K_XL.gguf' },
    { kind: 'replaced', text: '--ctx-size 204800' },
    { kind: 'override', text: '--ctx-size 131072' },
    { kind: 'plain', text: '-ctk q8_0 -ctv q8_0 --jinja' },
  ];
  return (
    <>
      <Sub title={CONTENT.optionsTitle} note={CONTENT.optionsNote} />
      <Cols>
        <Stage onPanel>
          <OptionGroup label={c.option.group} value={option} onValueChange={setOption}>
            <OptionCard
              value="lower"
              title={c.option.lower}
              aside={
                <>
                  <StateGlyph name="ready" size={12} />
                  {c.option.fits}
                </>
              }
              description={c.option.lowerDetail}
            />
            <OptionCard
              value="ram"
              title={c.option.ram}
              aside={
                <>
                  <StateGlyph name="half" size={12} />
                  {c.option.slower}
                </>
              }
              description={c.option.ramDetail}
            />
            <OptionCard value="ask" title={c.option.ask} aside={<span className="text-fg-3">{c.option.waits}</span>} description={c.option.askDetail} />
          </OptionGroup>
        </Stage>
        <Stage onPanel>
          <OptionGroup label={c.option.engineGroup} value={engine} onValueChange={setEngine}>
            <OptionCard
              density="roomy"
              value="llama"
              title={ENGINE.llama}
              aside={<Tag>{c.option.recommended}</Tag>}
              description={c.option.llamaDetail}
            />
            <LockedOption
              density="roomy"
              value="vllm"
              title={ENGINE.vllm}
              description={c.option.vllmDetail}
              why={c.option.vllmWhy}
              whyNotLead={c.option.vllmLead}
            />
          </OptionGroup>
        </Stage>
        <Stage onPanel className="grid gap-5">
          <CounterRow
            counters={[
              { label: c.counter.inFlight, value: '2' },
              { label: c.counter.waiting, value: '0' },
              { label: c.counter.requests, value: '41' },
              { label: c.counter.last, value: '12', unit: c.counter.secondsAgo },
            ]}
          />
          <ReasonBlock title={c.reason.title}>{c.reason.text}</ReasonBlock>
          <CopyRow value="uv pip install --require-hashes -r requirements.txt" copyLabel={c.btn.copy} copiedLabel={c.btn.copied} onCopy={copyAction} />
        </Stage>
        <Stage onPanel className="grid gap-4">
          <PrecedenceLadder
            heading={c.precedence.heading}
            label={c.precedence.label}
            steps={[c.precedence.raw, c.precedence.expert, c.precedence.preset, c.precedence.engine]}
          />
          <CommandPreview
            label={c.command.label}
            overrideLabel={c.command.overrides}
            replacedLabel={c.command.replaced}
            parts={parts}
          />
        </Stage>
      </Cols>
    </>
  );
}

export function Content() {
  const section = sectionOf('content');
  return (
    <Section {...section}>
      <PageHeads />
      <ConnectCards />
      <Tags />
      <CardStates />
      <ModelRows />
      <ModelCards />
      <Building />
    </Section>
  );
}

