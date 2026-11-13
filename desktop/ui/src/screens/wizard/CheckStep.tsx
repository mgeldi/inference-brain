// Step one: what this PC has (read from the product snapshot), what other programs have left on it
// (the read-only scan, when the shell can run it), and the language of the window. Nothing here
// changes the machine: finds are shown where they are, and the steps after this one are what
// adopts them.
import { FolderOpen } from 'lucide-react';
import type { ReactNode } from 'react';

import type { ProductSnapshot, UiPrefs } from '../../api';
import { useApi, useAppState, useStore } from '../../app/AppContext';
import { Verdict } from '../../components/state/Verdict';
import { StateGlyph } from '../../components/state/StateGlyph';
import type { GlyphName } from '../../components/state/glyphs';
import { Card } from '../../components/ui/Card';
import { Icon } from '../../components/ui/Icon';
import { Note } from '../../components/ui/Note';
import { SegmentedControl } from '../../components/ui/SegmentedControl';
import { useI18n } from '../../i18n/react';
import { MIDDLE_DOT } from '../../lib/symbols';
import { useFacts } from '../engines/useFacts';
import { backendName } from './engineWords';
import { holdsModels, isProgram, rowsOf, type FoundRow } from './found';
import type { Nav } from './nav';
import { pcFactsOf, wslOf } from './pc';
import { StepHead, StepShell } from './StepShell';
import type { Scan } from './useWizardData';
import { gbText } from '../../lib/size';

function Row({ glyph, label, children }: { readonly glyph: GlyphName; readonly label: string; readonly children: ReactNode }) {
  return (
    <div className="grid h-12 grid-cols-[20px_150px_minmax(0,1fr)] items-center gap-x-3 border-t border-line px-4 first:border-t-0 max-[959px]:grid-cols-[20px_110px_minmax(0,1fr)]">
      <StateGlyph name={glyph} />
      <span className="text-fg-2">{label}</span>
      <span className="min-w-0 text-fg [overflow-wrap:anywhere]">{children}</span>
    </div>
  );
}

function Hardware({ product }: { readonly product: ProductSnapshot }) {
  const i18n = useI18n();
  const { t } = i18n;
  const api = useApi();
  const pc = pcFactsOf(product.hardware);
  // WSL2 only where an engine here needs it, as its guided setup detected it (the engine facts).
  const watch = product.runtimes.map((runtime) => `${runtime.id}@${runtime.version}`).join(' ');
  const wsl = wslOf(useFacts(api, watch).facts, new Set(product.runtimes.map((runtime) => runtime.backend)));
  const engines = i18n.format.list(wsl?.backends.map((backend) => backendName(i18n, backend)) ?? []);
  const card = pc.gpu === null ? null : pc.gpu.gb === null ? pc.gpu.name : `${pc.gpu.name} ${MIDDLE_DOT} ${gbText(i18n, pc.gpu.gb)}`;
  return (
    <>
      <Card aria-label={t('wizard.check.group')}>
        <Row glyph={pc.gpu === null ? 'half' : 'ready'} label={t('wizard.check.gpu')}>
          {card ?? <span className="text-fg-2">{t('wizard.check.noGpu')}</span>}
        </Row>
        {pc.gpu === null ? null : (
          <Row glyph={pc.driver === null ? 'stopped' : 'ready'} label={t('wizard.check.driver')}>
            {pc.driver ?? <span className="text-fg-2">{t('wizard.check.notRead')}</span>}
          </Row>
        )}
        <Row glyph={pc.ramGb === null ? 'stopped' : 'ready'} label={t('wizard.check.memory')}>
          {pc.ramGb === null ? <span className="text-fg-2">{t('wizard.check.notRead')}</span> : gbText(i18n, pc.ramGb)}
        </Row>
        {wsl === null ? null : (
          <Row glyph={wsl.done ? 'ready' : 'stopped'} label={t('wizard.check.wsl')}>
            <span className={wsl.done ? undefined : 'text-fg-2'}>{wsl.done ? (wsl.found ?? t('wizard.check.wslFound')) : t('wizard.check.wslMissing', { engines })}</span>
          </Row>
        )}
      </Card>
      <Verdict
        className="mt-4"
        wrapMeta
        state={pc.gpu === null ? 'half' : 'ready'}
        statement={t(pc.gpu === null ? 'wizard.check.verdictNoGpu' : 'wizard.check.verdictGpu')}
        meta={t(pc.gpu === null ? 'wizard.check.verdictNoGpuBody' : 'wizard.check.verdictGpuBody')}
      />
    </>
  );
}

function FoundCard({ row }: { readonly row: FoundRow }) {
  const { t, tn } = useI18n();
  const title =
    row.kind === 'lm-studio-models' || row.kind === 'huggingface-cache'
      ? tn(`wizard.check.found.models.${row.kind}`, row.models)
      : row.kind === 'lm-studio-runtime' || row.kind === 'llama-server-path'
        ? t(`wizard.check.found.programs.${row.kind}`)
        : '';
  return (
    <div className="grid grid-cols-[16px_minmax(0,1fr)] gap-x-3 gap-y-0.5 border-t border-line px-4 py-3.5 first:border-t-0">
      <Icon icon={FolderOpen} className="mt-0.5 text-fg-2" />
      <b className="font-medium">{title}</b>
      <span className="col-start-2 text-xs leading-[18px] text-fg-3">
        {t(holdsModels(row.kind) ? 'wizard.check.found.modelsBody' : 'wizard.check.found.programsBody')}
      </span>
    </div>
  );
}

function Found({ scan }: { readonly scan: Scan }) {
  const { t } = useI18n();
  if (scan.state === 'loading') return null;
  if (scan.state === 'unavailable' || scan.state === 'failed') {
    return <Note className="mt-4">{t(scan.state === 'failed' ? 'wizard.check.found.failed' : 'wizard.check.found.unavailable')}</Note>;
  }
  const rows = rowsOf(scan.installs).filter((row) => holdsModels(row.kind) || isProgram(row.kind));
  if (rows.length === 0) return <Note className="mt-4">{t('wizard.check.found.none')}</Note>;
  return (
    <Card aria-label={t('wizard.check.found.group')} className="mt-4">
      {rows.map((row) => (
        <FoundCard key={row.kind} row={row} />
      ))}
    </Card>
  );
}

const LANGUAGES: readonly { readonly value: UiPrefs['language']; readonly label: 'workspace.languageAuto' | 'workspace.languageEn' | 'workspace.languageDe' }[] = [
  { value: 'auto', label: 'workspace.languageAuto' },
  { value: 'en', label: 'workspace.languageEn' },
  { value: 'de', label: 'workspace.languageDe' },
];

function Language() {
  const { t } = useI18n();
  const store = useStore();
  const language = useAppState((state) => state.prefs?.language ?? 'auto');
  return (
    <Card className="mt-4 flex flex-wrap items-center justify-between gap-3 px-4 py-3">
      <span className="font-medium">{t('workspace.language')}</span>
      <SegmentedControl<UiPrefs['language']>
        label={t('workspace.language')}
        size="sm"
        value={language}
        options={LANGUAGES.map((entry) => ({ value: entry.value, label: t(entry.label) }))}
        onValueChange={(value) => {
          void store.setPrefs({ language: value });
        }}
      />
    </Card>
  );
}

/** Step one: check this PC. */
export function CheckStep({ product, nav }: { readonly product: ProductSnapshot; readonly nav: Nav }) {
  const { t } = useI18n();
  return (
    <StepShell step="check" onGo={nav.go} onBack={nav.back} primary={{ label: t('wizard.check.next'), onClick: nav.next }}>
      <StepHead title={t('wizard.check.title')} lead={t('wizard.check.lead')} />
      <Hardware product={product} />
      <Found scan={nav.scan} />
      <Language />
    </StepShell>
  );
}
