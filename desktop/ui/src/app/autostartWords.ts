// The words of "Start at login" when it is not on: what the snapshot says while the setting is on
// (`autostart_issue`) and what the shell sends beside a refused toggle (`autostart_foreign_entry`,
// `autostart_build_folder`). The sentence of the core names a file; the window says what happened
// and what to do, in its language, and the sentence is in the log. A session that runs no autostart
// entries (`autostart_manual`) is a fact of its own: the entry is harmless there, and the person adds
// a line to the compositor's startup list.
import type { ProductSnapshot } from '../api';

/** The four sentences; none has a placeholder. */
export type AutostartKey = 'settings.general.autostartForeign' | 'settings.general.autostartBuildFolder' | 'settings.general.autostartDisabled' | 'settings.general.autostartMissing';

/** Why the setting is on and "Start at login" is not (`autostart_issue` of the snapshot). */
export type AutostartIssue = NonNullable<ProductSnapshot['autostart_issue']>;

/** What to add by hand while the session runs no autostart entries (`autostart_manual` of the snapshot). */
export type ManualStart = NonNullable<ProductSnapshot['autostart_manual']>;

/** Where the line goes, in a phrase that completes "Add this line to ...". */
export type ManualWhereKey =
  | 'settings.general.manualWhere.hyprland'
  | 'settings.general.manualWhere.hyprlandLua'
  | 'settings.general.manualWhere.sway'
  | 'settings.general.manualWhere.niri'
  | 'settings.general.manualWhere.other';

/** The phrase for the configuration a line belongs in. */
export function whereKey(list: ManualStart['list']): ManualWhereKey {
  switch (list) {
    case 'hyprland':
      return 'settings.general.manualWhere.hyprland';
    case 'hyprland_lua':
      return 'settings.general.manualWhere.hyprlandLua';
    case 'sway':
      return 'settings.general.manualWhere.sway';
    case 'niri':
      return 'settings.general.manualWhere.niri';
    case 'other':
      return 'settings.general.manualWhere.other';
  }
}

/** The sentence for an issue of the snapshot. */
export function issueKey(issue: AutostartIssue): AutostartKey {
  switch (issue) {
    case 'foreign_entry':
      return 'settings.general.autostartForeign';
    case 'build_folder':
      return 'settings.general.autostartBuildFolder';
    case 'disabled':
      return 'settings.general.autostartDisabled';
    case 'missing':
      return 'settings.general.autostartMissing';
  }
}

/** The sentence for a refused toggle, by the word the shell sent beside it; `null` for any other word. */
export function refusalKey(shell: string | null | undefined): AutostartKey | null {
  switch (shell) {
    case 'autostart_foreign_entry':
      return 'settings.general.autostartForeign';
    case 'autostart_build_folder':
      return 'settings.general.autostartBuildFolder';
    default:
      return null;
  }
}
