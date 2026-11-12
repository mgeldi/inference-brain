// The menu behind the workspace button: the four preferences the window owns (theme, contrast,
// language, detail level) as submenus, and the few commands of the window (logs, terminal view,
// hide to the tray, quit). Everything else is a screen.
import { Check, ChevronDown, ChevronRight } from 'lucide-react';
import { DropdownMenu } from 'radix-ui';
import type { ReactNode } from 'react';

import type { UiPrefs } from '../api';
import { InkMark } from '../components/ui/InkMark';
import { Icon } from '../components/ui/Icon';
import { MENU_ITEM, MENU_PANEL, MENU_SEPARATOR } from '../components/ui/menuStyles';
import { cn } from '../lib/cn';
import { useI18n } from '../i18n/react';
import type { MessageKey } from '../i18n';
import { BRAND_NAME } from './brand';
import { useApi, useAppState, useStore } from './AppContext';
import { driversOf } from '../screens/wizard/setupJob';

const CONTENT = cn(MENU_PANEL, 'z-(--ib-z-popover) min-w-[232px] data-[state=open]:animate-enter');

type Choice<T extends string> = readonly { readonly value: T; readonly label: MessageKey }[];

const THEMES: Choice<UiPrefs['theme']> = [
  { value: 'system', label: 'workspace.themeSystem' },
  { value: 'dark', label: 'workspace.themeDark' },
  { value: 'light', label: 'workspace.themeLight' },
];
const CONTRASTS: Choice<UiPrefs['contrast']> = [
  { value: 'normal', label: 'workspace.contrastNormal' },
  { value: 'high', label: 'workspace.contrastHigh' },
];
const LANGUAGES: Choice<UiPrefs['language']> = [
  { value: 'auto', label: 'workspace.languageAuto' },
  { value: 'en', label: 'workspace.languageEn' },
  { value: 'de', label: 'workspace.languageDe' },
];
const MODES: Choice<UiPrefs['mode']> = [
  { value: 'simple', label: 'workspace.modeSimple' },
  { value: 'expert', label: 'workspace.modeExpert' },
];

interface SubmenuProps<T extends string> {
  readonly label: string;
  readonly choices: Choice<T>;
  readonly value: T;
  readonly onChange: (value: T) => void;
}

function Submenu<T extends string>({ label, choices, value, onChange }: SubmenuProps<T>) {
  const { dynamic } = useI18n();
  const current = choices.find((choice) => choice.value === value);
  return (
    <DropdownMenu.Sub>
      <DropdownMenu.SubTrigger className={cn(MENU_ITEM, 'data-[state=open]:bg-press')}>
        {label}
        <span className="ml-auto flex items-center gap-1 text-xs text-fg-2">
          {current === undefined ? null : dynamic(current.label)}
          <Icon icon={ChevronRight} size={14} />
        </span>
      </DropdownMenu.SubTrigger>
      <DropdownMenu.Portal>
        <DropdownMenu.SubContent sideOffset={6} alignOffset={-5} className={cn(CONTENT, 'min-w-[176px]')}>
          <DropdownMenu.RadioGroup
            value={value}
            onValueChange={(next) => {
              const choice = choices.find((candidate) => candidate.value === next);
              if (choice !== undefined) onChange(choice.value);
            }}
          >
            {choices.map((choice) => (
              <DropdownMenu.RadioItem key={choice.value} value={choice.value} className={cn(MENU_ITEM, 'relative pl-7')}>
                <DropdownMenu.ItemIndicator className="absolute left-2 inline-flex">
                  <Icon icon={Check} size={14} />
                </DropdownMenu.ItemIndicator>
                {dynamic(choice.label)}
              </DropdownMenu.RadioItem>
            ))}
          </DropdownMenu.RadioGroup>
        </DropdownMenu.SubContent>
      </DropdownMenu.Portal>
    </DropdownMenu.Sub>
  );
}

function Command({ children, onSelect }: { readonly children: ReactNode; readonly onSelect: () => void }) {
  return (
    <DropdownMenu.Item className={MENU_ITEM} onSelect={onSelect}>
      {children}
    </DropdownMenu.Item>
  );
}

/** The workspace button of the sidebar and its menu. `rail` hides the name and the chevron. */
export function WorkspaceMenu() {
  const { t } = useI18n();
  const api = useApi();
  const store = useStore();
  const prefs = useAppState((state) => state.prefs);
  const product = useAppState((state) => state.product);
  // A Quit ends a setup that runs in this process: ask first (WIN-124), as the tray's Quit does.
  const quit = (): void => {
    const running = driversOf(product?.jobs ?? []).find((job) => job.status === 'queued' || job.status === 'running');
    if (running === undefined) {
      void api.shell.quit();
      return;
    }
    store.dispatch({ kind: 'quit-ask', label: running.setup.label, downloadedBytes: running.downloaded_bytes, totalBytes: running.total_bytes });
  };
  if (prefs === null) return null;
  const setPrefs = (change: Partial<UiPrefs>): void => {
    void store.setPrefs(change);
  };
  return (
    <DropdownMenu.Root modal={false}>
      <DropdownMenu.Trigger asChild>
        <button
          type="button"
          className="flex h-9 w-full items-center gap-2 rounded-md px-2 text-left transition-colors duration-(--ib-duration-fast) hover:bg-hover data-[state=open]:bg-hover max-[959px]:justify-center max-[959px]:px-0"
        >
          <InkMark />
          <b className="font-semibold max-[959px]:sr-only">{BRAND_NAME}</b>
          <Icon icon={ChevronDown} size={14} className="ml-auto text-fg-3 max-[959px]:hidden" />
        </button>
      </DropdownMenu.Trigger>
      <DropdownMenu.Portal>
        <DropdownMenu.Content align="start" sideOffset={4} collisionPadding={8} className={CONTENT}>
          <Submenu label={t('workspace.theme')} choices={THEMES} value={prefs.theme} onChange={(theme) => { setPrefs({ theme }); }} />
          <Submenu label={t('workspace.contrast')} choices={CONTRASTS} value={prefs.contrast} onChange={(contrast) => { setPrefs({ contrast }); }} />
          <Submenu label={t('workspace.language')} choices={LANGUAGES} value={prefs.language} onChange={(language) => { setPrefs({ language }); }} />
          <Submenu label={t('workspace.mode')} choices={MODES} value={prefs.mode} onChange={(mode) => { setPrefs({ mode }); }} />
          <DropdownMenu.Separator className={MENU_SEPARATOR} />
          <Command onSelect={() => void api.shell.openLogs()}>{t('workspace.openLogs')}</Command>
          <Command onSelect={() => void api.shell.openTerminalDashboard()}>{t('workspace.openTerminal')}</Command>
          <Command onSelect={() => void api.shell.hide()}>{t('workspace.hide')}</Command>
          <DropdownMenu.Separator className={MENU_SEPARATOR} />
          <Command onSelect={quit}>{t('workspace.quit')}</Command>
        </DropdownMenu.Content>
      </DropdownMenu.Portal>
    </DropdownMenu.Root>
  );
}
