import { renderToStaticMarkup } from 'react-dom/server';
import { afterEach, describe, expect, it, vi } from 'vitest';

import { LineChart } from '../charts/LineChart';
import { ModelCard } from '../domain/ModelCard';
import { TokenField } from '../domain/TokenField';
import { FitLabel } from '../state/FitLabel';
import { InlineEmpty } from './EmptyState';
import { Note } from './Note';
import { SegmentedControl } from './SegmentedControl';
import { Switch } from './Switch';
import { Tag } from './Tag';
import { TooltipProvider } from './Tooltip';

const noop = (): void => undefined;

afterEach(() => {
  vi.restoreAllMocks();
});

describe('tag_is_neutral_unless_strong', () => {
  const words = { plain: "Installed", strong: "Recommended" };
  it('outlines a plain tag and fills the one that is strong', () => {
    const plain = renderToStaticMarkup(<Tag>{words.plain}</Tag>);
    const strong = renderToStaticMarkup(<Tag strong>{words.strong}</Tag>);

    expect(plain).toContain('border-line-strong');
    expect(plain).not.toContain('bg-primary');
    expect(strong).toContain('bg-primary');
    expect(strong).toContain('text-on-primary');
    expect(strong).not.toContain('border-line-strong');
  });
});

describe('note_is_plain_unless_warn', () => {
  it('is a plain line by default and a tinted block with the warning sign for a warning', () => {
    const words = { plain: 'Plain', warn: 'Warn', lead: 'Careful.' };
    const plain = renderToStaticMarkup(<Note>{words.plain}</Note>);
    const warn = renderToStaticMarkup(
      <Note tone="warn" lead={words.lead}>
        {words.warn}
      </Note>,
    );

    expect(plain).not.toContain('bg-warn-soft');
    expect(warn).toContain('bg-warn-soft');
    expect(warn).toContain('text-warn-fg');
    expect(warn).toContain('Careful.');
  });
});

describe('inline_empty_sits_on_the_surface', () => {
  it('puts its sentence in a span of its own surface, so no gridline runs through it', () => {
    const words = 'Paused while no model runs';
    const html = renderToStaticMarkup(<InlineEmpty>{words}</InlineEmpty>);

    expect(html).toContain(`<span class="rounded-sm bg-surface px-2">${words}</span>`);
  });
});

describe('fit_label_wraps_to_two_lines', () => {
  it('lets the verdict take two lines and keeps the whole text as its title', () => {
    const words = 'Uses memory, slower';
    const html = renderToStaticMarkup(<FitLabel tone="half" label={words} />);

    expect(html).toContain('line-clamp-2');
    expect(html).not.toContain('truncate');
    expect(html).toContain(`title="${words}"`);
  });
});

describe('model_card_repo_line_is_optional', () => {
  const fit = { gpuGb: 8, ramGb: 0, label: 'Fits' };
  const verdict = { tone: 'good' as const, label: 'Fits' };

  it('draws the repo slug when there is one and no empty line when there is none', () => {
    const named = renderToStaticMarkup(<ModelCard state="ready" name="Aster" repo="acme-labs/Aster" fit={fit} verdict={verdict} tags={[]} />);
    const plain = renderToStaticMarkup(<ModelCard state="ready" name="Aster" repo="" fit={fit} verdict={verdict} tags={[]} />);

    expect(named).toContain('acme-labs/Aster');
    expect(plain).not.toContain('font-mono');
  });
});

describe('switch_has_role_switch', () => {
  it('renders a button with role switch, its state and its label', () => {
    const html = renderToStaticMarkup(<Switch label="Start at login" defaultChecked />);

    expect(html).toContain('role="switch"');
    expect(html).toContain('aria-checked="true"');
    expect(html).toContain('Start at login');
  });

  it('names a switch without a visible label by aria-label', () => {
    const html = renderToStaticMarkup(<Switch ariaLabel="Start at login" />);

    expect(html).toContain('aria-label="Start at login"');
    expect(html).toContain('aria-checked="false"');
  });
});

describe('segmented_control_is_a_radio_group', () => {
  const options = [
    { value: 'f16', label: 'F16' },
    { value: 'q8', label: 'Q8_0' },
    { value: 'q4', label: 'Q4_0', disabled: true },
  ] as const;

  it('is a named radiogroup of radios, one checked, the disabled one marked', () => {
    const html = renderToStaticMarkup(
      <SegmentedControl label="KV cache precision" options={options} value="q8" onValueChange={noop} />,
    );

    expect(html).toContain('role="radiogroup"');
    expect(html).toContain('aria-label="KV cache precision"');
    expect(html.match(/role="radio"/g)).toHaveLength(3);
    expect(html.match(/aria-checked="true"/g)).toHaveLength(1);
    expect(html).toMatch(/<button[^>]*aria-checked="true"[^>]*>Q8_0<\/button>/);
    expect(html.match(/<button[^>]*disabled=""[^>]*>/g)).toHaveLength(1);
  });
});

describe('token_field_is_masked_by_default_and_never_logs', () => {
  const TOKEN = 'ib_test_0123456789abcdef0123456789abcdef';
  const MASK = 'ib_test_••••••••••••••••cdef';

  it('shows only the mask, and neither renders nor calls the shell', () => {
    const spies = (['log', 'info', 'warn', 'error', 'debug', 'trace'] as const).map((method) =>
      vi.spyOn(console, method).mockImplementation(noop),
    );
    const onReveal = vi.fn(() => Promise.resolve(TOKEN));
    const onCopy = vi.fn();

    const html = renderToStaticMarkup(
      <TooltipProvider>
        <TokenField
          label="API token"
          mask={MASK}
          onReveal={onReveal}
          onCopy={onCopy}
          showLabel="Show token"
          hideLabel="Hide token"
          copyLabel="Copy token"
          copiedLabel="Copied"
        />
      </TooltipProvider>,
    );

    expect(html).toContain(MASK);
    expect(html).not.toContain(TOKEN);
    expect(html).not.toContain('0123456789abcdef');
    expect(html).toContain('aria-pressed="false"');
    expect(html).toContain('aria-label="Show token"');
    expect(onReveal).not.toHaveBeenCalled();
    expect(onCopy).not.toHaveBeenCalled();
    for (const spy of spies) expect(spy).not.toHaveBeenCalled();
  });
});

describe('line_chart_offers_a_table_view_and_aria_summary', () => {
  it('is an image with the summary as its name, and a button for the table', () => {
    const html = renderToStaticMarkup(
      <TooltipProvider>
        <LineChart
          series={[{ id: 'decode', label: 'Decode speed', values: [10, 20, 30] }]}
          summary="Decode speed, last five minutes: now 30, average 20, peak 30"
          startLabel="5 min ago"
          endLabel="Now"
          formatValue={(value) => String(value)}
          tooltip={() => null}
          empty="No requests yet"
          table={{ showTable: 'Show as table', showChart: 'Show as chart', timeHeader: 'Time', rowLabel: (index) => `t${String(index)}` }}
        />
      </TooltipProvider>,
    );

    expect(html).toContain('role="img"');
    expect(html).toContain('aria-label="Decode speed, last five minutes: now 30, average 20, peak 30"');
    expect(html).toContain('Show as table');
    expect(html).toContain('aria-pressed="false"');
    expect(html).not.toContain('No requests yet');
  });

  it('keeps the axes and says why when there is no data', () => {
    const html = renderToStaticMarkup(
      <TooltipProvider>
        <LineChart
          series={[{ id: 'decode', label: 'Decode speed', values: [null, null] }]}
          summary="Decode speed, no data"
          startLabel="5 min ago"
          endLabel="Now"
          formatValue={(value) => String(value)}
          tooltip={() => null}
          empty="No requests yet"
          table={{ showTable: 'Show as table', showChart: 'Show as chart', timeHeader: 'Time', rowLabel: () => '' }}
        />
      </TooltipProvider>,
    );

    expect(html).toContain('No requests yet');
    expect(html).toContain('5 min ago');
    expect(html).not.toContain('class="stroke-iris"');
  });
});
