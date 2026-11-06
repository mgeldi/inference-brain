import {
  Activity,
  ArrowLeftRight,
  ArrowRight,
  Bell,
  Check,
  ChevronDown,
  ChevronRight,
  ChevronsUpDown,
  CircleAlert,
  CircleCheck,
  Copy,
  Cpu,
  Download,
  Ellipsis,
  ExternalLink,
  Eye,
  EyeOff,
  FolderOpen,
  HardDrive,
  House,
  Inbox,
  Info,
  KeyRound,
  Layers,
  MemoryStick,
  Minus,
  Monitor,
  Moon,
  Network,
  Package,
  PanelLeft,
  Pause,
  Play,
  Plus,
  Power,
  RefreshCw,
  RotateCcw,
  ScrollText,
  Search,
  SlidersHorizontal,
  Sun,
  Terminal,
  Trash2,
  TriangleAlert,
  X,
  Zap,
} from 'lucide-react';
import type { LucideIcon } from 'lucide-react';

import { Icon } from '../../../components/ui/Icon';
import { ICONS } from '../docs';
import { Code, RowFlex, Section, Stage } from '../layout';
import { sectionOf } from './sectionOf';

/** Icon, its Lucide name and the role the catalog gives it (the role is a key of copy.icon). */
const SET: readonly { readonly icon: LucideIcon; readonly name: string; readonly role: string }[] = [
  { icon: House, name: 'house', role: 'home' },
  { icon: Layers, name: 'layers', role: 'models' },
  { icon: Network, name: 'network', role: 'roles' },
  { icon: Cpu, name: 'cpu', role: 'engines' },
  { icon: Activity, name: 'activity', role: 'activity' },
  { icon: SlidersHorizontal, name: 'sliders-horizontal', role: 'settings' },
  { icon: Search, name: 'search', role: 'search' },
  { icon: Copy, name: 'copy', role: 'copy' },
  { icon: Check, name: 'check', role: 'copied' },
  { icon: Eye, name: 'eye', role: 'reveal' },
  { icon: EyeOff, name: 'eye-off', role: 'hide' },
  { icon: KeyRound, name: 'key-round', role: 'token' },
  { icon: ArrowRight, name: 'arrow-right', role: 'sendTest' },
  { icon: ArrowLeftRight, name: 'arrow-left-right', role: 'switchModel' },
  { icon: Moon, name: 'moon', role: 'sleep' },
  { icon: Zap, name: 'zap', role: 'wake' },
  { icon: Download, name: 'download', role: 'download' },
  { icon: Plus, name: 'plus', role: 'add' },
  { icon: Minus, name: 'minus', role: 'remove' },
  { icon: X, name: 'x', role: 'close' },
  { icon: Ellipsis, name: 'ellipsis', role: 'more' },
  { icon: Info, name: 'info', role: 'info' },
  { icon: TriangleAlert, name: 'triangle-alert', role: 'warn' },
  { icon: CircleAlert, name: 'circle-alert', role: 'fieldError' },
  { icon: CircleCheck, name: 'circle-check', role: 'done' },
  { icon: ChevronDown, name: 'chevron-down', role: 'open' },
  { icon: ChevronRight, name: 'chevron-right', role: 'next' },
  { icon: ChevronsUpDown, name: 'chevrons-up-down', role: 'select' },
  { icon: MemoryStick, name: 'memory-stick', role: 'ram' },
  { icon: HardDrive, name: 'hard-drive', role: 'disk' },
  { icon: Terminal, name: 'terminal', role: 'rawArgs' },
  { icon: ScrollText, name: 'scroll-text', role: 'log' },
  { icon: RefreshCw, name: 'refresh-cw', role: 'retry' },
  { icon: RotateCcw, name: 'rotate-ccw', role: 'reset' },
  { icon: ExternalLink, name: 'external-link', role: 'openLink' },
  { icon: FolderOpen, name: 'folder-open', role: 'folder' },
  { icon: Trash2, name: 'trash-2', role: 'delete' },
  { icon: Power, name: 'power', role: 'stop' },
  { icon: Pause, name: 'pause', role: 'pause' },
  { icon: Play, name: 'play', role: 'start' },
  { icon: Bell, name: 'bell', role: 'notices' },
  { icon: Sun, name: 'sun', role: 'light' },
  { icon: Package, name: 'package', role: 'enginePackage' },
  { icon: Inbox, name: 'inbox', role: 'empty' },
  { icon: PanelLeft, name: 'panel-left', role: 'sidebar' },
  { icon: Monitor, name: 'monitor', role: 'display' },
];

import { useCopy } from '../SpecimenContext';

export function Icons() {
  const c = useCopy();
  const section = sectionOf('icons');
  const roles = c.icon as Readonly<Record<string, string>>;
  return (
    <Section {...section}>
      <Stage>
        <div className="grid gap-1 [grid-template-columns:repeat(auto-fill,minmax(min(100%,128px),1fr))]">
          {SET.map((entry) => (
            <div key={entry.name} className="grid justify-items-center gap-2 rounded-md px-1 py-3 text-fg-2">
              <Icon icon={entry.icon} />
              <span className="text-center font-mono text-2xs leading-4 text-fg-3">
                {entry.name}
                <br />
                <span className="font-sans">{roles[entry.role]}</span>
              </span>
            </div>
          ))}
        </div>
      </Stage>
      <RowFlex className="mt-3 gap-6 text-fg-2">
        {ICONS.sizes.map((size) => (
          <span key={size} className="flex items-center gap-2.5">
            <Icon icon={Copy} size={size} />
            <Code>{size}</Code>
          </span>
        ))}
        <span className="text-fg-3">{ICONS.glyphNote}</span>
      </RowFlex>
    </Section>
  );
}
