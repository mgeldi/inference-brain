import { FolderOpen, Layers, Plus, TriangleAlert, X } from 'lucide-react';
import type { ReactNode } from 'react';
import { useState } from 'react';

import { MemoryRail } from '../../../components/domain/MemoryRail';
import { OptionCard, OptionGroup } from '../../../components/domain/OptionCard';
import { StateGlyph } from '../../../components/state/StateGlyph';
import { StatusPill } from '../../../components/state/StatusPill';
import { Verdict } from '../../../components/state/Verdict';
import { Button, IconButton } from '../../../components/ui/Button';
import { Dialog, DialogBody, DialogClose, DialogContent, DialogFooter, DialogTrigger } from '../../../components/ui/Dialog';
import { EmptyState } from '../../../components/ui/EmptyState';
import { Icon } from '../../../components/ui/Icon';
import { InfoBubble } from '../../../components/ui/InfoBubble';
import { Note } from '../../../components/ui/Note';
import { SegmentedControl } from '../../../components/ui/SegmentedControl';
import { Sheet, SheetBody, SheetClose, SheetContent, SheetFooter, SheetHeader, SheetSurface, SHEET_TITLE_CLASS, SheetTrigger } from '../../../components/ui/Sheet';
import { Stepper } from '../../../components/ui/Field';
import { Switch } from '../../../components/ui/Switch';
import { Tabs, TabsContent, TabsList, TabsTrigger } from '../../../components/ui/Tabs';
import { Kbd, Tag } from '../../../components/ui/Tag';
import { Tooltip } from '../../../components/ui/Tooltip';
import { ToastPreview, Toaster, type ToastData } from '../../../components/ui/Toast';
import { MIDDLE_DOT } from '../../../lib/symbols';
import { OVERLAYS } from '../docs';
import { fill } from '../format';
import { Cap, RowFlex, Section, Stage, Sub } from '../layout';
import { LITERAL, MODEL, ROWS } from '../sample';
import { useCopy, useNumber } from '../SpecimenContext';
import { ModelPickerDemo } from '../ModelPickerDemo';
import { sectionOf } from './sectionOf';

function SheetBodyDemo() {
  const c = useCopy();
  const n = useNumber();
  const [kv, setKv] = useState('q8');
  const [slots, setSlots] = useState(2);
  const [login, setLogin] = useState(true);
  return (
    <>
      <section>
        <div className="mb-2.5 flex items-center gap-1.5">
          <h4 className="m-0 text-sm font-semibold">{c.sheet.memory}</h4>
          <span className="inline-flex items-center gap-1 text-xs text-fg-3">
            {c.tag.estimate}
            <InfoBubble label={c.sheet.estimateInfo}>{c.sheet.estimateHelp}</InfoBubble>
          </span>
        </div>
        <MemoryRail
          pool={c.memory.gpu32}
          used={n(27.5, 1)}
          capacityText={c.memory.gb}
          capacity={32}
          columns={2}
          segments={[
            { kind: 'weights', amount: 21.4, label: c.sheet.weights, valueText: n(21.4, 1) },
            { kind: 'cache', amount: 4.2, label: c.memory.cache, valueText: n(4.2, 1) },
            { kind: 'engine', amount: 1.9, label: c.sheet.engineDrafting, valueText: n(1.9, 1) },
            { kind: 'other', amount: 0.6, label: c.memory.other, valueText: n(0.6, 1) },
          ]}
          summary={fill(c.memory.railSummary, { used: n(27.5, 1), capacity: n(32) })}
        />
        <Verdict className="mt-3.5" state="ready" statement={c.verdict.fits} meta={fill(c.verdict.toSpare, { gb: n(3.9, 1) })} />
      </section>
      <section>
        <div className="mb-2.5 flex items-center gap-1.5">
          <h4 className="m-0 text-sm font-semibold">{c.seg.expert}</h4>
          <span className="ml-auto text-xs text-fg-3">{c.sheet.presetsFill}</span>
        </div>
        <SettingRow label={c.seg.kv} description={c.sheet.kvHelp} badge={c.slider.overridden}>
          <SegmentedControl
            label={c.seg.kv}
            value={kv}
            onValueChange={setKv}
            disabled
            className="w-[200px]"
            options={[
              { value: 'f16', label: 'F16' },
              { value: 'q8', label: 'Q8_0' },
              { value: 'q4', label: 'Q4_0' },
            ]}
          />
        </SettingRow>
        <SettingRow label={c.field.parallelSlots} description={c.sheet.slotsHelp}>
          <Stepper value={slots} min={1} max={8} onValueChange={setSlots} labels={{ decrease: c.field.fewer, increase: c.field.more, value: c.field.parallelSlots }} />
        </SettingRow>
        <SettingRow label={c.sheet.startAtLogin} description={c.sheet.startAtLoginHelp}>
          <Switch ariaLabel={c.sheet.startAtLogin} checked={login} onCheckedChange={setLogin} />
        </SettingRow>
      </section>
      <section>
        <ModelPickerDemo />
      </section>
    </>
  );
}

function SettingRow({ label, description, badge, children }: { readonly label: string; readonly description: string; readonly badge?: string; readonly children: ReactNode }) {
  return (
    <div className="grid grid-cols-[minmax(0,1fr)_auto] items-center gap-x-5 gap-y-1 border-t border-line py-4 first:border-t-0 first:pt-0">
      <span className="flex items-center gap-1.5 font-medium">
        {label}
        {badge === undefined ? null : <span className="inline-flex h-[18px] items-center rounded-sm bg-warn-soft px-1.5 text-2xs font-medium text-warn-fg">{badge}</span>}
      </span>
      <span className="col-start-1 text-xs leading-[18px] text-fg-3">{description}</span>
      <div className="col-start-2 row-[1/3]">{children}</div>
    </div>
  );
}

function InlineSheet() {
  const c = useCopy();
  const n = useNumber();
  const [mode, setMode] = useState('expert');
  return (
    <>
      <Sub first title={OVERLAYS.sheetTitle} note={OVERLAYS.sheetNote} />
      <div className="relative grid min-h-[640px] overflow-hidden rounded-xl border border-line bg-panel [grid-template-columns:minmax(0,1fr)_min(var(--ib-drawer-w),100%)] max-[1099px]:[grid-template-columns:minmax(0,1fr)_min(var(--ib-drawer-w),calc(100%-48px))]">
        <div className="relative p-5 max-[799px]:hidden">
          <div aria-hidden="true" className="pointer-events-none absolute inset-0 z-1 bg-dimmer" />
          <div className="overflow-hidden rounded-xl border border-line bg-surface shadow-hi">
            <div className="grid h-(--ib-row-head) grid-cols-[minmax(0,1fr)_80px] items-center gap-4 border-b border-line bg-panel px-4 text-xs text-fg-3">
              <span>{c.row.heads[0]}</span>
              <span>{c.row.heads[2]}</span>
            </div>
            {ROWS.slice(0, 3).map((row, index) => (
              <div
                key={row.id}
                className={`grid grid-cols-[minmax(0,1fr)_80px] items-center gap-4 px-4 py-2.5 ${index === 0 ? 'bg-iris-soft' : ''} ${index < 2 ? 'border-b border-line' : ''}`}
              >
                <span className="flex min-w-0 items-center gap-2.5">
                  <StateGlyph name={row.state} />
                  <span className="min-w-0">
                    <b className="block truncate text-md leading-5 font-medium">{row.name}</b>
                    <span className="block truncate text-xs leading-4 text-fg-3">{row.secondary}</span>
                  </span>
                </span>
                <span className="text-fg-2 tabular-nums">{fill(c.memory.sizeGb, { gb: n(row.sizeGb, 1) })}</span>
              </div>
            ))}
          </div>
        </div>
        <Tabs value={mode} onValueChange={setMode} asChild>
          <SheetSurface aria-label={MODEL.name} className="max-[799px]:col-span-2">
            <SheetHeader
              title={<h3 className={SHEET_TITLE_CLASS}>{MODEL.name}</h3>}
              identifier={MODEL.repo}
              close={<IconButton icon={X} label={c.btn.close} />}
              chips={
                <>
                  <Tag>{MODEL.quant}</Tag>
                  <Tag>{LITERAL.size}</Tag>
                  <Tag>{c.tag.moe}</Tag>
                  <Tag>{c.fact.engine}</Tag>
                  <StatusPill state="ready" label={c.state.loaded} />
                </>
              }
            />
            <TabsList aria-label={c.seg.mode}>
              <TabsTrigger value="simple">{c.seg.simple}</TabsTrigger>
              <TabsTrigger value="expert">{c.seg.expert}</TabsTrigger>
            </TabsList>
            <TabsContent value="simple" className="overflow-y-auto px-5 pt-5 pb-7 text-fg-3">
              {c.seg.expertNote}
            </TabsContent>
            <TabsContent value="expert" className="min-h-0">
              <SheetBody>
                <SheetBodyDemo />
              </SheetBody>
            </TabsContent>
            <SheetFooter
              summary={
                <>
                  <span>{c.sheet.replaces}</span>
                  <span className="text-fg-3">
                    {MIDDLE_DOT} {c.sheet.cacheSaved}
                  </span>
                </>
              }
            >
              <Button variant="ghost">{c.btn.cancel}</Button>
              <Button variant="primary">{c.btn.loadModel}</Button>
            </SheetFooter>
          </SheetSurface>
        </Tabs>
      </div>
      <div className="mt-3 ml-auto max-w-[560px] overflow-hidden rounded-xl border border-line bg-panel">
        <SheetFooter
          className="border-t-0"
          summary={
            <>
              <StateGlyph name="failed" />
              <span>{c.sheet.blocked}</span>
            </>
          }
        >
          <Button variant="ghost">{c.btn.cancel}</Button>
          <Button variant="primary" disabled>
            {c.btn.loadModel}
          </Button>
        </SheetFooter>
      </div>
      <Cap className="text-right">{OVERLAYS.sheetBlockedCaption}</Cap>
    </>
  );
}

function LiveOverlays() {
  const c = useCopy();
  const [toasts, setToasts] = useState<readonly ToastData[]>([]);
  const [option, setOption] = useState('lower');
  const push = (kind: ToastData['kind']) => {
    const id = `${kind}-${String(Date.now())}`;
    const titles = { neutral: c.toast.copied, info: c.toast.copied, good: c.toast.ready, warn: c.toast.partly, bad: c.toast.failed } as const;
    setToasts((current) => [{ id, kind, title: titles[kind], description: kind === 'warn' ? c.toast.partlyDetail : kind === 'bad' ? c.toast.failedDetail : undefined }, ...current]);
  };
  return (
    <>
      <Sub title={OVERLAYS.liveTitle} note={OVERLAYS.liveNote} />
      <Stage>
        <RowFlex className="gap-3">
          <Dialog>
            <DialogTrigger asChild>
              <Button>{c.live.openDialog}</Button>
            </DialogTrigger>
            <DialogContent
              title={c.live.dialogTitle}
              description={c.live.dialogText}
              icon={<Icon icon={TriangleAlert} className="text-warn" />}
            >
              <DialogBody>
                <ModelPickerDemo />
                <OptionGroup label={c.option.group} value={option} onValueChange={setOption}>
                  <OptionCard value="lower" title={c.option.lower} description={c.option.lowerDetail} aside={<><StateGlyph name="ready" size={12} />{c.option.fits}</>} />
                  <OptionCard value="ram" title={c.option.ram} description={c.option.ramDetail} aside={<><StateGlyph name="half" size={12} />{c.option.slower}</>} />
                </OptionGroup>
              </DialogBody>
              <DialogFooter summary={c.live.measured}>
                <DialogClose asChild>
                  <Button variant="ghost">{c.btn.cancel}</Button>
                </DialogClose>
                <DialogClose asChild>
                  <Button variant="primary">{c.live.startLower}</Button>
                </DialogClose>
              </DialogFooter>
            </DialogContent>
          </Dialog>
          <Sheet>
            <SheetTrigger asChild>
              <Button>{c.live.openSheet}</Button>
            </SheetTrigger>
            <SheetContent
              title={MODEL.name}
              identifier={MODEL.repo}
              closeLabel={c.btn.close}
              footer={
                <SheetFooter summary={<span>{c.sheet.replaces}</span>}>
                  <SheetClose asChild>
                    <Button variant="ghost">{c.btn.cancel}</Button>
                  </SheetClose>
                  <Button variant="primary">{c.btn.loadModel}</Button>
                </SheetFooter>
              }
            >
              <SheetBodyDemo />
            </SheetContent>
          </Sheet>
          <Button
            onClick={() => {
              push('good');
            }}
          >
            {c.live.toastGood}
          </Button>
          <Button
            onClick={() => {
              push('warn');
            }}
          >
            {c.live.toastWarn}
          </Button>
          <Button
            onClick={() => {
              push('bad');
            }}
          >
            {c.live.toastBad}
          </Button>
          <Tooltip content={c.tooltip.copyAddress} kbd={c.tooltip.copyKey}>
            <Button variant="ghost">{c.live.hoverMe}</Button>
          </Tooltip>
        </RowFlex>
      </Stage>
      <Toaster
        toasts={toasts}
        onDismiss={(id) => {
          setToasts((current) => current.filter((toast) => toast.id !== id));
        }}
        dismissLabel={c.btn.dismiss}
        regionLabel={c.toast.region}
      />
    </>
  );
}

function ToastsAndTips() {
  const c = useCopy();
  const n = useNumber();
  const samples: readonly ToastData[] = [
    { id: 'good', kind: 'good', title: c.toast.ready, description: c.toast.readyDetail },
    { id: 'neutral', kind: 'neutral', title: c.toast.copiedAddress },
    { id: 'warn', kind: 'warn', title: c.toast.partly, description: c.toast.partlyDetail, action: { label: c.btn.details, onSelect: () => undefined } },
    { id: 'bad', kind: 'bad', title: c.toast.failed, description: c.toast.failedDetail, action: { label: c.btn.viewLog, onSelect: () => undefined } },
  ];
  return (
    <div className="mt-2 grid items-start gap-10 [grid-template-columns:auto_minmax(0,1fr)] max-[1099px]:grid-cols-1">
      <div>
        <Sub first title={OVERLAYS.toastTitle} note={OVERLAYS.toastNote} />
        <div className="grid w-(--ib-toast-w) max-w-full gap-2">
          {samples.map((toast) => (
            <ToastPreview key={toast.id} toast={toast} dismissLabel={c.btn.dismiss} />
          ))}
        </div>
        <Cap className="max-w-[360px]">{OVERLAYS.toastCaption}</Cap>
      </div>
      <div>
        <Sub first title={OVERLAYS.tooltipTitle} note={OVERLAYS.tooltipNote} />
        <RowFlex className="items-start gap-6">
          <div className="w-[260px] rounded-md bg-surface-2 px-2.5 py-2 text-xs leading-[18px] text-fg-2 shadow-pop">{c.slider.contextHelp}</div>
          <div className="rounded-md bg-surface-2 px-2 py-1.5 text-xs leading-4 shadow-pop">
            <b className="font-semibold tabular-nums">{n(118.4, 1)}</b> {c.chart.unit} <span className="text-fg-3">{fill(c.chart.ago, { time: n(90) })}</span>
          </div>
          <div className="rounded-md bg-surface-2 px-2 py-1.5 text-xs leading-4 shadow-pop">
            {c.tooltip.copyAddress} <Kbd className="ml-1.5">{c.tooltip.copyKey}</Kbd>
          </div>
        </RowFlex>
        <Sub title={OVERLAYS.noteTitle} />
        <Note lead={c.note.lead}>{c.note.text}</Note>
        <Sub title={OVERLAYS.emptyTitle} note={OVERLAYS.emptyNote} />
        <Stage onPanel>
          <EmptyState
            className="min-h-[220px]"
            icon={Layers}
            title={c.empty.title}
            description={c.empty.text}
            actions={
              <>
                <Button variant="primary" icon={Plus}>
                  {c.btn.getModel}
                </Button>
                <Button variant="ghost" icon={FolderOpen}>
                  {c.btn.addFolder}
                </Button>
              </>
            }
          />
        </Stage>
      </div>
    </div>
  );
}

export function Overlays() {
  const section = sectionOf('overlays');
  return (
    <Section {...section}>
      <InlineSheet />
      <LiveOverlays />
      <ToastsAndTips />
    </Section>
  );
}

