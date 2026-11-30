// The route table: one entry per screen, with the words and the icon the sidebar, the top bar, the
// palette and the placeholder share. A screen replaces its `element`; the shell does not change.
import { Activity, Cpu, Layers, House, Network, Rocket, SlidersHorizontal, Zap } from 'lucide-react';
import type { LucideIcon } from 'lucide-react';

import type { MessageKey } from '../i18n';

export interface PageInfo {
  /** The path in the hash router. */
  readonly path: string;
  readonly title: MessageKey;
  readonly icon: LucideIcon;
}

export const HOME: PageInfo = { path: '/', title: 'nav.home', icon: House };
export const MODELS: PageInfo = { path: '/models', title: 'nav.models', icon: Layers };
export const ROLES: PageInfo = { path: '/roles', title: 'nav.roles', icon: Network };
export const ENGINES: PageInfo = { path: '/engines', title: 'nav.engines', icon: Cpu };
export const ACTIVITY: PageInfo = { path: '/activity', title: 'nav.activity', icon: Activity };
/** The cost history: what the CPU and the GPU used over any period, and what it cost. */
export const ENERGY: PageInfo = { path: '/energy', title: 'nav.energy', icon: Zap };
export const SETTINGS: PageInfo = { path: '/settings', title: 'nav.settings', icon: SlidersHorizontal };
export const WIZARD: PageInfo = { path: '/wizard', title: 'nav.setup', icon: Rocket };
/** The wizard opened on its recommendation step (`RECOMMENDATION_ASK`): the palette's and the models' way back to it. */
export const RECOMMENDATION: PageInfo = { path: '/wizard', title: 'nav.recommend', icon: Rocket };
/** `/models/:key`: a model's page, under Models in the breadcrumb. */
export const MODEL_DETAIL: PageInfo = { path: '/models/:key', title: 'nav.model', icon: Layers };

/** The pages of the sidebar, in order: the two daily ones, then the "Advanced" group. */
export const MAIN_PAGES: readonly PageInfo[] = [HOME, MODELS];
export const ADVANCED_PAGES: readonly PageInfo[] = [ROLES, ENGINES, ACTIVITY, ENERGY, SETTINGS];
export const ALL_PAGES: readonly PageInfo[] = [...MAIN_PAGES, ...ADVANCED_PAGES];

/** The model catalog and registrations belonging to one backend. */
export const ENGINE_MODELS: PageInfo = { path: '/engines/:backend/models', title: 'nav.models', icon: Cpu };
export function engineModelsPath(backend: string): string {
  return `/engines/${encodeURIComponent(backend)}/models`;
}

/** The address of a model's page. */
export function modelPath(key: string): string {
  return `/models/${encodeURIComponent(key)}`;
}

/** The page a location belongs to, for the top bar and the announcements. */
export function pageOf(pathname: string): PageInfo {
  if (/^\/engines\/[^/]+\/models\/?$/.test(pathname)) return ENGINE_MODELS;
  if (pathname.startsWith('/models/')) return MODEL_DETAIL;
  if (pathname === WIZARD.path) return WIZARD;
  return ALL_PAGES.find((page) => page.path === pathname) ?? HOME;
}
