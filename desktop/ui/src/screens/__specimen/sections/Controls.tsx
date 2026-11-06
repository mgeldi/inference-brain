import { ArrowLeftRight, Check, Copy, Download, Ellipsis, Moon, Plus, Search, Trash2, X, Info } from 'lucide-react';
import type { LucideIcon } from 'lucide-react';
import { useState } from 'react';

import { Button, IconButton, type ButtonVariant } from '../../../components/ui/Button';
import { Checkbox } from '../../../components/ui/Checkbox';
import { Field, FieldMessage, Input, Stepper, Textarea } from '../../../components/ui/Field';
import { InfoBubble } from '../../../components/ui/InfoBubble';
import { MENU_GROUP_LABEL, MENU_ITEM, MENU_META, MENU_PANEL, MENU_SEPARATOR } from '../../../components/ui/menuStyles';
import { Icon } from '../../../components/ui/Icon';
import { Select } from '../../../components/ui/Select';
import { SegmentedControl } from '../../../components/ui/SegmentedControl';
import { Slider } from '../../../components/ui/Slider';
import { Switch } from '../../../components/ui/Switch';
import { Tabs, TabsContent, TabsList, TabsTrigger } from '../../../components/ui/Tabs';
import { Kbd } from '../../../components/ui/Tag';
import { cn } from '../../../lib/cn';
import { CONTROLS } from '../docs';
import { Cap, Code, Cols, RowFlex, Section, Stage, Sub } from '../layout';
import { CONTEXT_STOPS, GERMAN_PLACEMENT, LITERAL } from '../sample';
import { useCopy } from '../SpecimenContext';
import { sectionOf } from './sectionOf';

const FORCES = [undefined, 'hover', 'active', 'focus', undefined, undefined] as const;
const VARIANTS: readonly { readonly variant: ButtonVariant; readonly icon: LucideIcon }[] = [
  { variant: 'primary', icon: Plus },
  { variant: 'secondary', icon: ArrowLeftRight },
  { variant: 'ghost', icon: Moon },
  { variant: 'danger', icon: Trash2 },
];

function ButtonMatrix() {
  const c = useCopy();
  const labels: Readonly<Record<ButtonVariant, readonly [string, string]>> = {
    primary: [c.btn.getModel, c.btn.loading],
    secondary: [c.btn.switchModel, c.btn.sending],
    ghost: [c.btn.sleep, c.btn.sleepingBusy],
    danger: [c.btn.deleteFiles, c.btn.deleting],
  };
  const [head0, ...heads] = CONTROLS.buttonColumns;
  return (
    <div className="-m-1 overflow-x-auto p-1">
      <div className="grid items-center gap-x-4 gap-y-3 [grid-template-columns:90px_repeat(6,max-content)]">
        <span />
        {[head0, ...heads].map((head) => (
          <span key={head} className="text-xs font-medium text-fg-3">
            {head}
          </span>
        ))}
        {VARIANTS.map(({ variant, icon }, row) => {
          const [label, busy] = labels[variant];
          return [
            <span key={`${variant}-label`} className="text-xs text-fg-3">
              {CONTROLS.buttonRows[row]}
            </span>,
            ...FORCES.map((force, column) => (
              <Button
                key={`${variant}-${String(column)}`}
                variant={variant}
                icon={icon}
                data-ib-force={force}
                disabled={column === 4}
                busy={column === 5}
              >
                {column === 5 ? busy : label}
              </Button>
            )),
          ];
        })}
      </div>
    </div>
  );
}

function Buttons() {
  const c = useCopy();
  return (
    <>
      <Sub title={CONTROLS.buttonsTitle} note={CONTROLS.buttonsNote} />
      <Stage>
        <ButtonMatrix />
        <RowFlex className="mt-5 gap-3">
          <Button variant="primary" size="sm">
            {c.btn.small}
          </Button>
          <Button>{c.btn.medium}</Button>
          <Button variant="primary" size="lg" icon={Download}>
            {c.btn.large}
          </Button>
          <Button variant="primary" icon={Plus} kbd={<Kbd>{c.nav.searchKey}</Kbd>}>
            {c.btn.getModel}
          </Button>
          <span className="w-3" />
          <IconButton icon={Ellipsis} label={c.btn.more} />
          <IconButton icon={Copy} label={c.btn.copy} data-ib-force="hover" />
          <IconButton icon={Check} label={c.btn.copied} done />
          <IconButton icon={X} label={c.btn.close} dense />
          <IconButton icon={Copy} label={c.btn.copy} disabled />
        </RowFlex>
        <Cap>{CONTROLS.buttonsCaption}</Cap>
      </Stage>
    </>
  );
}

function Fields() {
  const c = useCopy();
  const [reasoning, setReasoning] = useState('k4');
  const [slots, setSlots] = useState(1);
  return (
    <>
      <Sub title={CONTROLS.fieldsTitle} note={CONTROLS.fieldsNote} />
      <Stage>
        <Cols n={3}>
          {[
            { force: undefined, message: c.field.stateDefault, error: false, disabled: false, value: '8081' },
            { force: 'hover', message: c.field.stateHover, error: false, disabled: false, value: '8081' },
            { force: 'focus', message: c.field.stateFocus, error: false, disabled: false, value: '8081' },
            { force: undefined, message: c.field.portError, error: true, disabled: false, value: '80' },
            { force: undefined, message: c.field.disabledNote, error: false, disabled: true, value: '8081' },
          ].map((entry) => (
            <Field
              key={entry.message}
              label={c.field.port}
              hint={c.field.portHint}
              message={entry.message}
              tone={entry.error ? 'error' : 'neutral'}
            >
              {(control) => <Input {...control} numeric defaultValue={entry.value} disabled={entry.disabled} data-ib-force={entry.force} />}
            </Field>
          ))}
          <Field label={c.field.modelFolder} hint={c.field.folderHint} message={c.field.readonlyNote}>
            {(control) => <Input {...control} mono readOnly defaultValue="D:\Models" />}
          </Field>
        </Cols>
        <Cols n={3} className="mt-6">
          <Field label={c.field.search} message={c.field.placeholderNote}>
            {(control) => <Input {...control} leading={Search} placeholder={c.field.searchPlaceholder} />}
          </Field>
          <Field label={c.field.reasoningBudget}>
            {(control) => (
              <div className="grid gap-1">
                <Select
                  id={control.id}
                  label={c.field.reasoningBudget}
                  value={reasoning}
                  onValueChange={setReasoning}
                  entries={[
                    {
                      group: c.field.thinkingTokens,
                      items: [
                        { value: 'off', label: c.field.off },
                        { value: 'k1', label: c.field.k1 },
                        { value: 'k4', label: c.field.k4 },
                        { value: 'k16', label: c.field.k16 },
                      ],
                    },
                    { separator: true },
                    { value: 'none', label: c.field.noLimit, disabled: true, meta: c.field.needs64 },
                  ]}
                />
                <div className={cn(MENU_PANEL, 'w-60')} role="presentation" aria-hidden="true">
                  <div className={MENU_GROUP_LABEL}>{c.field.thinkingTokens}</div>
                  <div className={MENU_ITEM}>{c.field.off}</div>
                  <div className={MENU_ITEM}>{c.field.k1}</div>
                  <div className={cn(MENU_ITEM, 'bg-press')}>
                    {c.field.k4}
                    <Icon icon={Check} size={14} className="ml-auto" />
                  </div>
                  <div className={MENU_ITEM}>{c.field.k16}</div>
                  <div className={MENU_SEPARATOR} />
                  <div aria-disabled="true" className={cn(MENU_ITEM, 'opacity-(--ib-disabled-opacity)')}>
                    {c.field.noLimit}
                    <span className={MENU_META}>{c.field.needs64}</span>
                  </div>
                </div>
              </div>
            )}
          </Field>
          <div className="grid gap-1.5">
            <Field label={c.field.parallelSlots}>
              {() => (
                <RowFlex>
                  <Stepper
                    value={slots}
                    min={1}
                    max={8}
                    onValueChange={setSlots}
                    labels={{ decrease: c.field.fewer, increase: c.field.more, value: c.field.parallelSlots }}
                  />
                  <span className="text-fg-3">{c.field.slotsRange}</span>
                </RowFlex>
              )}
            </Field>
            <Field label={c.field.rawArgs} className="mt-3.5">
              {(control) => (
                <>
                  <Textarea {...control} defaultValue="--jinja --no-mmap --ctx-size 131072" data-ib-force="focus" />
                  <FieldMessage tone="warn">
                    <Code>{LITERAL.flag}</Code> {c.field.overridesContext}
                  </FieldMessage>
                </>
              )}
            </Field>
          </div>
        </Cols>
      </Stage>
    </>
  );
}

function Segments() {
  const c = useCopy();
  const [kv, setKv] = useState('q8');
  const [preset, setPreset] = useState('quality');
  const [placement, setPlacement] = useState('auto');
  const [german, setGerman] = useState('auto');
  const [filter, setFilter] = useState('all');
  const [mode, setMode] = useState('simple');
  const rows = CONTROLS.segmentedRows;
  return (
    <>
      <Sub title={CONTROLS.segmentedTitle} note={CONTROLS.segmentedNote} />
      <Stage>
        <div className="grid items-center gap-x-4 gap-y-3 [grid-template-columns:120px_minmax(0,1fr)] max-[639px]:[grid-template-columns:1fr]">
          <span className="text-xs text-fg-3">{rows[0]}</span>
          <RowFlex className="gap-4">
            <SegmentedControl
              label={c.seg.kv}
              value={kv}
              onValueChange={setKv}
              className="w-[220px]"
              options={[
                { value: 'f16', label: 'F16' },
                { value: 'q8', label: 'Q8_0' },
                { value: 'q4', label: 'Q4_0' },
              ]}
            />
            <span className="text-fg-3">{CONTROLS.segmentedCaptions[0]}</span>
          </RowFlex>
          <span className="text-xs text-fg-3">{rows[1]}</span>
          <RowFlex className="gap-4">
            <SegmentedControl
              label={c.seg.preset}
              forceFocus="quality"
              value={preset}
              onValueChange={setPreset}
              options={[
                { value: 'quality', label: c.seg.quality },
                { value: 'balanced', label: c.seg.balanced },
                { value: 'speed', label: c.seg.speed, disabled: true },
              ]}
            />
            <span className="text-fg-3">{CONTROLS.segmentedCaptions[1]}</span>
          </RowFlex>
          <span className="text-xs text-fg-3">{rows[2]}</span>
          <SegmentedControl
            block
            label={c.seg.placement}
            value={placement}
            onValueChange={setPlacement}
            options={[
              { value: 'auto', label: c.seg.auto },
              { value: 'gpu', label: c.seg.allGpu },
              { value: 'split', label: c.seg.split },
              { value: 'experts', label: c.seg.experts },
            ]}
          />
          <span className="text-xs text-fg-3">{rows[3]}</span>
          <SegmentedControl
            block
            label={c.seg.placement}
            value={german}
            onValueChange={setGerman}
            options={GERMAN_PLACEMENT}
          />
          <span className="text-xs text-fg-3">{rows[4]}</span>
          <Tabs value={filter} onValueChange={setFilter} className="justify-self-start">
            <TabsList variant="segmented" aria-label={c.seg.filter}>
              <TabsTrigger variant="segmented" value="all">
                {c.seg.all}
              </TabsTrigger>
              <TabsTrigger variant="segmented" value="gpu">
                {c.fit.fitsGpu}
              </TabsTrigger>
              <TabsTrigger variant="segmented" value="ram">
                {c.seg.needsRam}
              </TabsTrigger>
            </TabsList>
            <TabsContent value="all" />
            <TabsContent value="gpu" />
            <TabsContent value="ram" />
          </Tabs>
          <span className="text-xs text-fg-3">{rows[5]}</span>
          <Tabs value={mode} onValueChange={setMode} className="max-w-[560px] rounded-lg border border-line bg-panel">
            <TabsList className="px-3" aria-label={c.seg.mode}>
              <TabsTrigger value="simple">{c.seg.simple}</TabsTrigger>
              <TabsTrigger value="expert">{c.seg.expert}</TabsTrigger>
            </TabsList>
            <TabsContent value="simple" className="px-4 py-3 text-fg-3">
              {c.seg.expertNote}
            </TabsContent>
            <TabsContent value="expert" className="px-4 py-3 text-fg-3">
              {c.seg.expertNote}
            </TabsContent>
          </Tabs>
        </div>
      </Stage>
    </>
  );
}

function Sliders() {
  const c = useCopy();
  const stops = CONTEXT_STOPS.map((label) => ({ label, valueText: `${label} ${c.slider.tokens}` }));
  const [index, setIndex] = useState(6);
  const [focusIndex, setFocusIndex] = useState(2);
  const [hoverIndex, setHoverIndex] = useState(4);
  return (
    <>
      <Sub title={CONTROLS.sliderTitle} note={CONTROLS.sliderNote} />
      <Cols>
        <Stage onPanel>
          <Slider
            label={c.slider.context}
            stops={stops}
            index={index}
            onIndexChange={setIndex}
            valueLabel={
              <>
                <b>{stops[index]?.label}</b> {c.slider.tokens}
              </>
            }
            info={<InfoBubble label={c.slider.whatIsContext}>{c.slider.contextHelp}</InfoBubble>}
            helper={c.slider.helper}
          />
        </Stage>
        <Stage onPanel>
          <Slider
            label={c.slider.context}
            stops={stops}
            index={5}
            onIndexChange={() => undefined}
            overriddenBy={c.slider.overridden}
            valueLabel={
              <>
                <b>{LITERAL.context128}</b> {c.slider.tokens}
              </>
            }
          />
          <RowFlex className="mt-4 gap-6">
            <span className="text-fg-3">{CONTROLS.sliderCaptions[0]}</span>
            <Slider
              bare
              className="w-40"
              label={c.slider.focus}
              stops={stops.slice(0, 5)}
              index={Math.min(focusIndex, 4)}
              onIndexChange={setFocusIndex}
              force="focus"
              valueLabel={null}
            />
            <span className="text-fg-3">{CONTROLS.sliderCaptions[1]}</span>
            <Slider
              bare
              className="w-[120px]"
              label={c.slider.hover}
              stops={stops.slice(0, 5)}
              index={Math.min(hoverIndex, 4)}
              onIndexChange={setHoverIndex}
              force="hover"
              valueLabel={null}
            />
            <span className="text-fg-3">{CONTROLS.sliderCaptions[2]}</span>
          </RowFlex>
        </Stage>
      </Cols>
    </>
  );
}

function Toggles() {
  const c = useCopy();
  return (
    <>
      <Sub title={CONTROLS.toggleTitle} note={CONTROLS.toggleNote} />
      <Stage>
        <RowFlex className="gap-7">
          <Switch label={c.toggle.off} />
          <Switch label={c.toggle.on} defaultChecked />
          <Switch label={c.toggle.hover} data-ib-force="hover" />
          <Switch label={c.toggle.focus} defaultChecked data-ib-force="focus" />
          <Switch label={c.toggle.disabled} disabled />
          <Switch label={c.toggle.disabledOn} defaultChecked disabled />
        </RowFlex>
        <RowFlex className="mt-5 gap-7">
          <Checkbox label={c.toggle.checkboxOn} defaultChecked />
          <Checkbox label={c.toggle.checkboxOff} />
          <Checkbox label={c.toggle.checkboxDisabled} disabled />
          <span className="flex items-center gap-1.5 text-fg-3">
            <Icon icon={Info} size={14} />
            {c.toggle.checkboxNote}
          </span>
        </RowFlex>
      </Stage>
    </>
  );
}

export function Controls() {
  const section = sectionOf('controls');
  return (
    <Section {...section}>
      <Buttons />
      <Fields />
      <Segments />
      <Sliders />
      <Toggles />
    </Section>
  );
}
