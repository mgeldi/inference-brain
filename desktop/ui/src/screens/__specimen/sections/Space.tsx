import { Button } from '../../../components/ui/Button';
import { IconButton } from '../../../components/ui/Button';
import { Input } from '../../../components/ui/Field';
import { Icon } from '../../../components/ui/Icon';
import { cn } from '../../../lib/cn';
import { ArrowLeftRight, Copy, Layers } from 'lucide-react';
import { SPACE } from '../docs';
import { Cap, Code, Cols, DocTable, RowFlex, Section, Stage, Sub, Td, Tr } from '../layout';
import { useCopy } from '../SpecimenContext';
import { sectionOf } from './sectionOf';

const STEPS = [2, 4, 6, 8, 10, 12, 16, 20, 24, 28, 32, 40, 48, 64] as const;
const RADII = ['rounded-sm', 'rounded-md', 'rounded-lg', 'rounded-xl', 'rounded-full'] as const;

const LEVELS = [
  'border border-line bg-ground',
  'border border-line bg-panel',
  'border border-line bg-surface shadow-hi',
  'border-l border-line-strong bg-panel shadow-drawer',
  'bg-surface-2 shadow-pop',
] as const;

export function Space() {
  const c = useCopy();
  const section = sectionOf('space');
  return (
    <Section {...section}>
      <Cols>
        <Stage>
          <div className="flex flex-wrap items-end gap-[9px]">
            {STEPS.map((step) => (
              <div key={step} className="grid justify-items-center gap-1.5 text-2xs text-fg-3 tabular-nums">
                <i
                  className="block bg-iris-soft shadow-[inset_0_0_0_1px_color-mix(in_srgb,var(--ib-iris)_60%,transparent)]"
                  style={{ width: step, height: step }}
                />
                {step}
              </div>
            ))}
          </div>
          <Cap>{SPACE.spacingCaption}</Cap>
        </Stage>
        <Stage>
          <div className="flex flex-wrap gap-5">
            {SPACE.radii.map(([name, use], index) => (
              <div key={name} className="grid justify-items-center gap-2 text-xs text-fg-3">
                <span className={cn('h-12 border border-line-strong bg-surface-2', index === 4 ? 'w-12' : 'w-16', RADII[index])} />
                <span className="text-center">
                  {name}
                  <br />
                  {use}
                </span>
              </div>
            ))}
          </div>
          <Cap>{SPACE.radiiCaption}</Cap>
        </Stage>
      </Cols>
      <Sub title={SPACE.elevationTitle} note={SPACE.elevationNote} />
      <div className="grid gap-4 [grid-template-columns:repeat(auto-fit,minmax(min(100%,150px),1fr))]">
        {SPACE.levels.map((label, index) => (
          <div key={label} className={cn('grid h-24 place-items-end justify-items-start rounded-lg p-2.5 text-xs text-fg-2', LEVELS[index])}>
            {label}
          </div>
        ))}
      </div>
      <Stage flush className="mt-4">
        <DocTable>
          <tbody>
            {SPACE.shadows.map(([token, role]) => (
              <Tr key={token}>
                <Td>
                  <Code>{token}</Code>
                </Td>
                <Td note>{role}</Td>
              </Tr>
            ))}
          </tbody>
        </DocTable>
      </Stage>
      <Sub title={SPACE.focusTitle} note={SPACE.focusNote} />
      <Stage>
        <RowFlex className="gap-4">
          <Button icon={ArrowLeftRight} data-ib-force="focus">
            {c.btn.switchModel}
          </Button>
          <Button variant="primary" data-ib-force="focus">
            {c.btn.loadModel}
          </Button>
          <IconButton icon={Copy} label={c.btn.copy} data-ib-force="focus" tip={false} />
          <span
            data-ib-force="focus"
            className="flex h-(--ib-row-nav) w-40 items-center gap-2.5 rounded-md bg-surface-2 px-2.5 font-medium text-fg shadow-hi"
          >
            <Icon icon={Layers} />
            {c.nav.models}
          </span>
          <Input className="w-[220px]" defaultValue={c.field.testMessage} aria-label={c.field.testMessageLabel} data-ib-force="focus" />
          <Input className="w-40" defaultValue="8O81" aria-label={c.field.port} aria-invalid data-ib-force="focus" />
        </RowFlex>
      </Stage>
    </Section>
  );
}
