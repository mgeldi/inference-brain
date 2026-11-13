// The memory card: the three places a model's weights stand — the GPU, system memory, the disk —
// each bar on its own scale, full width being that place's capacity (owner, rc13: a shared scale
// drew a nearly full card as a third of a bar), what the PC has installed, and how much of the
// model's context was in use. Only measured numbers: the GPU rail cannot split the model into
// weights, cache and engine because the daemon reports the model's process as one figure; the
// system rail shows the model's part and, where the host reports its memory in use
// (`memory_used_mib`, FT1), the other apps' part beside it, as the sidebar meter does. A bar whose
// figure is missing is absent, never a zero and never a guess. The disk rail names its source: the
// kernel's measured mapping where the daemon read one (Task AA4), the arithmetic of the file's size
// where it answered `null`.
import { Card, CardHeader } from '../../components/ui/Card';
import { InfoBubble } from '../../components/ui/InfoBubble';
import { MemoryRail, type RailSegment } from '../../components/domain/MemoryRail';
import { Note } from '../../components/ui/Note';
import { useAppState } from '../../app/AppContext';
import { useI18n } from '../../i18n/react';
import type { ContextUse, GpuMemory, MemoryPools } from './homeData';
import { tokensShort, toGb } from './homeData';
import { gbFromMib, tenthsOf } from '../../lib/size';

interface MemoryCardProps {
  /** The card's memory; `null` when the daemon could not read it. */
  readonly gpu: GpuMemory | null;
  /** The card's name for the header, from the driver, even when its memory could not be read. */
  readonly gpuName: string | null;
  /** The three bars: the card, the model's part of system memory, and what stays on the disk. */
  readonly pools: MemoryPools;
  /** A model is the subject of the page: its row stays in the legend even at zero. */
  readonly hasModel: boolean;
  readonly context: ContextUse;
  /** Whether the context is something to show (a model is loaded). */
  readonly showContext: boolean;
  /** The PC's installed memory in MiB, from the hardware inventory. */
  readonly installedMib: number | null;
  /** The saved memory of the model that stepped aside: its name and size in bytes. */
  readonly saved: { readonly model: string; readonly bytes: number } | null;
}

/** The memory card. */
export function MemoryCard({ gpu, gpuName, pools, hasModel, context, showContext, installedMib, saved }: MemoryCardProps) {
  const i18n = useI18n();
  const { t, format } = i18n;
  const plain = useAppState((state) => (state.prefs?.mode ?? 'simple') === 'simple');
  const gb = (mib: number): string => format.number(toGb(mib), 1);
  // The legend's figures add up to the head (WIN-290): rounded together, not each on its own.
  const summed = (segments: readonly (Omit<RailSegment, 'valueText'> & { readonly mib: number })[]): RailSegment[] => {
    const tenths = tenthsOf(segments.map((segment) => segment.mib));
    return segments.map((segment, index) => ({ kind: segment.kind, amount: segment.amount, label: segment.label, valueText: format.number(tenths[index] ?? 0, 1) }));
  };
  const lentMib = gpu === null ? 0 : gpu.loans.reduce((sum, loan) => sum + loan.mib, 0);
  const gpuSegments: RailSegment[] =
    gpu === null
      ? []
      : summed([
          ...(hasModel && !gpu.modelUnknown ? [{ kind: 'weights' as const, amount: toGb(gpu.modelMib), label: t('home.memory.legendModel'), mib: gpu.modelMib }] : []),
          ...(gpu.loans.length === 0
            ? []
            : [
                {
                  kind: 'engine' as const,
                  amount: toGb(lentMib),
                  label: t('home.memory.legendLoan', { holder: format.list(gpu.loans.map((loan) => loan.holder)) }),
                  mib: lentMib,
                },
              ]),
          { kind: 'other' as const, amount: toGb(gpu.othersMib), label: t(gpu.modelUnknown ? 'home.memory.unattributed' : 'home.memory.legendOthers'), mib: gpu.othersMib },
        ]);

  // The system rail's model segment is the same colour as the GPU's: one model, three places.
  const ramSegments: RailSegment[] =
    pools.ram === null
      ? []
      : summed([
          { kind: 'weights' as const, amount: toGb(pools.ram.modelMib), label: t('home.memory.legendModel'), mib: pools.ram.modelMib },
          ...(pools.ram.othersMib === null
            ? []
            : [{ kind: 'other' as const, amount: toGb(pools.ram.othersMib), label: t('home.memory.legendOthers'), mib: pools.ram.othersMib }]),
        ]);
  const ramMib = pools.ram === null ? 0 : pools.ram.modelMib + (pools.ram.othersMib ?? 0);

  // The disk row has two sources, and the words say which one is shown (Task AA4): where the daemon
  // read the backend's memory map, the figure is measured — the model's mapped files less the part
  // of them that stands in RAM now — and the caption states the mapped size it stands against.
  // Where the daemon answered `null`, the older arithmetic of the file's size stands. The two are
  // never mixed, and a measured zero says in words that nothing lies on the disk.
  const diskStreamed = pools.streamedMib;
  const diskMeasured = pools.measured;
  const diskTotal = pools.measured ? pools.mappedMib : pools.fileMib;
  const diskLabel = t(pools.measured ? 'home.memory.diskMeasured' : 'home.memory.disk');
  const diskHint = t(pools.measured ? 'home.memory.diskMeasuredHint' : 'home.memory.diskHint');

  const peak = context.peakTokens;
  const total = context.totalTokens;
  const tokens = (value: number): string => tokensShort(value, format, t('unit.thousand'));

  return (
    <Card aria-labelledby="home-memory">
      <CardHeader level={2} title={<span id="home-memory">{t('home.memory.title')}</span>} meta={gpuName ?? undefined} />
      <div className="grid gap-5 p-4">
        {gpu === null ? (
          <Note>{t('home.memory.gpuUnreadable')}</Note>
        ) : (
          <MemoryRail
            pool={t('home.memory.gpu')}
            used={gb(gpu.usedMib)}
            capacityText={t('home.memory.gpuUnit', { total: format.number(toGb(gpu.totalMib), Number.isInteger(toGb(gpu.totalMib)) ? 0 : 1) })}
            capacity={toGb(Math.max(gpu.totalMib, gpu.usedMib))}
            segments={gpuSegments}
            legend={hasModel || gpu.loans.length > 0}
            summary={t('home.memory.gpuSummary', { used: gb(gpu.usedMib), total: gb(gpu.totalMib) })}
          />
        )}
        {pools.ram === null
          ? installedMib === null
            ? null
            : (
                <div className="flex flex-wrap items-baseline justify-between gap-x-3 gap-y-0.5">
                  <span className="text-fg-2">{t('home.memory.ram')}</span>
                  {/* The used figure arrives with FT1's `memory_used_mib`; without it the line says
                      only what is installed — the sidebar meter shows the same numbers. */}
                  <span className="ml-auto text-fg-3 tabular-nums" data-ram-install>
                    {pools.usedMib === null
                      ? t('home.memory.ramInstalled', { size: gbFromMib(i18n, installedMib) })
                      : t('home.memory.ramUsedOf', { used: gb(pools.usedMib), total: gb(installedMib) })}
                  </span>
                </div>
              )
          : (
              <MemoryRail
                pool={
                  <span className="flex items-center gap-1.5">
                    {t('home.memory.ram')}
                    <InfoBubble label={t('home.memory.ram')}>{t('home.memory.ramHint')}</InfoBubble>
                  </span>
                }
                used={gb(ramMib)}
                capacityText={
                  installedMib === null
                    ? t('home.memory.ramModel', { size: gb(pools.ram.modelMib) })
                    : t('home.memory.gpuUnit', { total: format.number(toGb(installedMib), Number.isInteger(toGb(installedMib)) ? 0 : 1) })
                }
                capacity={toGb(Math.max(installedMib ?? 0, ramMib))}
                segments={ramSegments}
                legend={ramSegments.length > 0}
                summary={
                  installedMib === null
                    ? t('home.memory.ramModel', { size: gb(pools.ram.modelMib) })
                    : t('home.memory.ramSummary', { used: gb(ramMib), total: gb(installedMib) })
                }
              />
            )}
        {diskStreamed === null
          ? diskMeasured
            ? (
                // Measured, and nothing of the model's files waits on the disk: say so — the person asked
                // where the model lies, and "nothing on the disk" is that answer, not a missing row.
                <p className="m-0 flex items-baseline justify-between gap-3 text-sm" data-disk-none>
                  <span className="text-fg-2">{t('home.memory.diskNoneLabel')}</span>
                  <span className="text-right text-fg-3">{t('home.memory.diskNone')}</span>
                </p>
              )
            : null
          : (
              <MemoryRail
                pool={
                  <span className="flex items-center gap-1.5">
                    {diskLabel}
                    <InfoBubble label={diskLabel}>{diskHint}</InfoBubble>
                  </span>
                }
                used={gb(diskStreamed)}
                capacityText={diskTotal === null ? undefined : t(diskMeasured ? 'home.memory.diskMapped' : 'home.memory.diskOf', { total: gb(diskTotal) })}
                capacity={toGb(Math.max(diskTotal ?? 0, diskStreamed))}
                segments={[{ kind: 'offload', amount: toGb(diskStreamed), label: diskLabel, valueText: gb(diskStreamed) }]}
                legend={false}
                summary={
                  diskTotal === null
                    ? t(diskMeasured ? 'home.memory.diskMappedAlone' : 'home.memory.diskAlone', { size: gb(diskStreamed) })
                    : t(diskMeasured ? 'home.memory.diskMappedSummary' : 'home.memory.diskSummary', { size: gb(diskStreamed), total: gb(diskTotal) })
                }
              />
            )}
        {showContext ? (
          total !== null && peak !== null ? (
            <MemoryRail
              pool={
                <span className="flex items-center gap-1.5">
                  {t('home.memory.context')}
                  <InfoBubble label={t('home.memory.context')}>{t('home.memory.contextHint')}</InfoBubble>
                </span>
              }
              used={tokens(peak)}
              capacityText={t('home.memory.contextValue', { total: tokens(total) })}
              capacity={total}
              segments={[{ kind: 'cache', amount: peak, label: t('home.memory.context'), valueText: tokens(peak) }]}
              legend={false}
              summary={`${t('home.memory.context')}: ${tokens(peak)} ${t('home.memory.contextValue', { total: tokens(total) })}`}
            />
          ) : plain ? null : (
            // The Simple view has no row that only says nothing was reported (WIN-296).
            <div className="flex flex-wrap items-baseline justify-between gap-x-3 gap-y-0.5">
              <span className="flex items-center gap-1.5 text-fg-2">
                {t('home.memory.context')}
                <InfoBubble label={t('home.memory.context')}>{t('home.memory.contextHint')}</InfoBubble>
              </span>
              <span className="ml-auto text-fg-3">{t('home.memory.contextUnknown')}</span>
            </div>
          )
        ) : null}
        {saved === null ? null : (
          <p className="m-0 text-xs leading-[18px] text-fg-3">
            {t('home.memory.saved', { model: saved.model, size: format.bytes(saved.bytes) })}
          </p>
        )}
      </div>
    </Card>
  );
}
