import { TriangleAlert } from 'lucide-react';

import { StateGlyph } from '../../../components/state/StateGlyph';
import { MODEL_STATES, type ModelState } from '../../../components/state/glyphs';
import { StateLine } from '../../../components/state/StateLine';
import { StatusPill } from '../../../components/state/StatusPill';
import { Icon } from '../../../components/ui/Icon';
import { STATES } from '../docs';
import { LiveModelCard } from '../../../components/domain/LiveModelCard';
import { Code, DocTable, RowFlex, Section, Stage, Sub, Td, Th, Tr } from '../layout';
import { useCopy } from '../SpecimenContext';
import { sectionOf } from './sectionOf';

export function States() {
  const c = useCopy();
  const section = sectionOf('states');
  const facts: Readonly<Record<ModelState, readonly string[]>> = {
    none: [c.fact.pickModel],
    loading: [c.fact.reading, c.fact.sixtyTwo],
    restoring: [c.fact.tokens],
    ready: [c.fact.engine, c.fact.uptime],
    sleeping: [c.fact.wakes],
    lent: [c.fact.toComfy, c.fact.minutesLeft],
    failed: [c.fact.oom],
  };
  return (
    <Section {...section}>
      <Stage flush>
        <DocTable>
          <thead>
            <tr>
              {STATES.head.map((head) => (
                <Th key={head}>{head}</Th>
              ))}
            </tr>
          </thead>
          <tbody>
            {MODEL_STATES.map((state, index) => (
              <Tr key={state}>
                <Td>
                  <StateGlyph name={state} progress={62} />
                </Td>
                <Td className="whitespace-nowrap">
                  <StatusPill state={state} label={c.state[state]} />
                </Td>
                <Td className="whitespace-nowrap">
                  <StateLine state={state} label={c.state[state]} facts={facts[state]} />
                </Td>
                <Td className="whitespace-nowrap">
                  <Code>{STATES.colours[index]}</Code>
                </Td>
                <Td note className="whitespace-nowrap">
                  {STATES.motions[index]}
                </Td>
                <Td note>{STATES.rules[index]}</Td>
              </Tr>
            ))}
          </tbody>
        </DocTable>
      </Stage>
      <Sub title={STATES.supportingTitle} note={STATES.supportingNote} />
      <Stage>
        <RowFlex className="gap-7">
          <span className="flex items-center gap-2">
            <span className="flex items-center gap-1.5 font-medium">
              <StateGlyph name="stopped" />
              {c.state.stopped}
            </span>
            <span className="text-fg-3">{STATES.supportingCaptions[0]}</span>
          </span>
          <span className="flex items-center gap-2">
            <span className="flex items-center gap-1.5 font-medium">
              <StateGlyph name="dl" progress={38} />
              {c.state.downloading} <span className="tabular-nums">{c.fact.thirtyEight}</span>
            </span>
            <span className="text-fg-3">{STATES.supportingCaptions[1]}</span>
          </span>
          <span className="flex items-center gap-2">
            <span className="flex items-center gap-1.5 font-medium">
              <StateGlyph name="half" />
              {c.state.half}
            </span>
            <span className="text-fg-3">{STATES.supportingCaptions[2]}</span>
          </span>
          <span className="flex items-center gap-2">
            <span className="flex items-center gap-1.5 font-medium">
              <Icon icon={TriangleAlert} className="text-warn" />
              {c.state.tight}
            </span>
            <span className="text-fg-3">{STATES.supportingCaptions[3]}</span>
          </span>
        </RowFlex>
      </Stage>
      <Sub title={STATES.footerTitle} note={STATES.footerNote} />
      <div className="grid gap-3 [grid-template-columns:repeat(auto-fit,minmax(min(100%,200px),220px))]">
        <LiveModelCard state="ready" name="Qwen 3.6 35B-A3B" detail={c.nav.liveDetail} />
        <LiveModelCard state="loading" name="Qwen 3.6 35B-A3B" detail={c.nav.loadingDetail} />
        <LiveModelCard state="lent" name="ComfyUI" detail={c.nav.lentDetail} />
        <LiveModelCard state="failed" name="Qwen 3.6 35B-A3B" detail={c.nav.failedDetail} />
      </div>
    </Section>
  );
}
