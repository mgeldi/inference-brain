//! The tray: the state of the daemon as an icon, a tooltip and a menu.
//!
//! The menu is the library's data ([`inference_brain::desktop::tray`]) rendered twice: as
//! [`entries`] — the same list with the words of one language and a stable id per entry, which is
//! what a test reads and what a click resolves through — and as the toolkit's objects, which need a
//! running event loop and are built by [`build`] and updated by [`refresh`].
//!
//! The pictures are the committed state icons of `assets/tray/`, the seven the tray app has always
//! used, put into the binary at compile time: the shell ships no icon folder of its own. The words
//! are the table in `text.rs`, in the language of the window.
//!
//! A refresh is called on every dashboard the poller published: the tooltip is the status line
//! and goes out when its words moved, and the icon and the menu are rebuilt only when their part of
//! the state changed. Each part has a print of its own ([`Seen`]): the icon's is the state, the menu's is a
//! 64-bit hash of every entry as the owner reads it, language included, so a switch of model or of
//! language is always seen, and a poll per second is still not a reason to redraw a tray per second.
//!
//! The toolkit flips a check item on its own when it is clicked, before the action it stands for
//! has run, and an action that fails would leave the mark wrong. So the shell redraws the whole tray
//! after every click the worker carries out, whatever the stamp says ([`TrayView::redraw`]). The
//! clicks the shell carries out on the thread that heard them are one table here
//! ([`answers_at_once`]): the icon, "Open window" and "Quit". They answer no check box, and the
//! toolkit answers a `TrayIcon::set_*` on its own main thread — which, for those three, the
//! handler is.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use inference_brain::desktop::tray::{
    TrayAction, TrayIcon as IconState, TrayItem, TrayLabel, TrayState,
};
use tauri::image::Image;
use tauri::include_image;
use tauri::menu::{
    CheckMenuItem, Menu, MenuId, MenuItem, MenuItemKind, PredefinedMenuItem, Submenu,
};
use tauri::tray::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Runtime};

use crate::commands::ShellError;
use crate::text::{Lang, info_text, label_key, title, tooltip, tray_text};

/// The id namespace of the tray's clicks.
const ID: &str = "tray";
/// The id of a model entry, in the list: `{ID}:model:{key}`.
const MODEL: &str = "tray:model:";

/// What kind of toolkit object an entry becomes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    /// A line between the groups.
    Separator,
    /// Words that answer no click.
    Info,
    /// A plain item.
    Item,
    /// An item with a box, checked or not: "Start at login", a model of the list.
    Check,
    /// The header of the model list, which holds the check items that follow it.
    Submenu,
}

/// One entry of the menu, in one language.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Entry {
    /// The toolkit object it becomes.
    pub kind: Kind,
    /// What the owner reads.
    pub text: String,
    /// Whether a click answers now.
    pub enabled: bool,
    /// The state of the box of a [`Kind::Check`] entry.
    pub checked: bool,
    /// The id a click comes back as.
    pub id: String,
    /// The key of the words, for a test and for a language switch.
    pub label: Option<TrayLabel>,
    /// What the click asks for. `None` for a line that answers nothing.
    pub action: Option<TrayAction>,
}

fn entry_id(label: TrayLabel, model: Option<&str>) -> String {
    match model {
        Some(key) => format!("{MODEL}{key}"),
        None => format!("{ID}:{}", label_key(label)),
    }
}

/// The id a click on `action` comes back as.
pub(crate) fn action_id(action: &TrayAction) -> String {
    match action {
        TrayAction::OpenWindow => entry_id(TrayLabel::OpenWindow, None),
        TrayAction::OpenDashboard => entry_id(TrayLabel::OpenDashboard, None),
        TrayAction::OpenHibernationSettings => entry_id(TrayLabel::HibernationSettings, None),
        TrayAction::StartDaemon => entry_id(TrayLabel::StartDaemon, None),
        TrayAction::Start { model } => entry_id(TrayLabel::StartModel, Some(model)),
        TrayAction::Stop => entry_id(TrayLabel::StopModel, None),
        TrayAction::Restart => entry_id(TrayLabel::RestartModel, None),
        TrayAction::SetModelLoadingPaused(_) => entry_id(TrayLabel::PauseModelLoading, None),
        TrayAction::RevokeLease => entry_id(TrayLabel::TakeBackGpu, None),
        TrayAction::OpenLogs => entry_id(TrayLabel::OpenLogs, None),
        TrayAction::ToggleAutostart => entry_id(TrayLabel::StartAtLogin, None),
        TrayAction::Quit => entry_id(TrayLabel::Quit, None),
    }
}

/// The clicks the shell carries out on the thread that heard them, because none of them can wait:
/// a click on the icon itself (the empty id), "Open window" and "Quit". A window's `show` and
/// `set_focus` are posts and a stop runs on a thread of its own, so the toolkit is back in its
/// loop before either could be noticed. Every other entry is a request bound to seconds (a lease
/// taken back, a model started), a spawn, a file write, or a check box whose tray must be drawn
/// again, and goes to the worker: one of those queued behind another must not stand between a
/// person and their window.
pub(crate) fn answers_at_once(id: &str) -> bool {
    id.is_empty() || id == action_id(&TrayAction::OpenWindow) || id == action_id(&TrayAction::Quit)
}

/// The menu as data: the library's entries, in order, in `lang`, each with the id it answers under.
/// The model list is flattened — the submenu's header first, then one entry per model — so a test
/// reads the whole menu in one pass.
pub(crate) fn entries(state: &TrayState, lang: Lang) -> Vec<Entry> {
    state
        .items
        .iter()
        .enumerate()
        .flat_map(|(index, item)| one_entry(index, item, lang))
        .collect()
}

/// One [`TrayItem`] as the entries it becomes: one, except the model list, which is a header and a
/// row per model.
fn one_entry(index: usize, item: &TrayItem, lang: Lang) -> Vec<Entry> {
    match item {
        TrayItem::Separator => vec![line(
            Kind::Separator,
            String::new(),
            format!("{ID}:separator-{index}"),
        )],
        TrayItem::Info(text) => vec![line(
            Kind::Info,
            info_text(text, lang),
            format!("{ID}:info-{index}"),
        )],
        TrayItem::Action {
            label,
            enabled,
            action,
        } => vec![Entry {
            enabled: *enabled,
            label: Some(*label),
            action: Some(action.clone()),
            ..line(
                Kind::Item,
                tray_text(*label, lang).to_string(),
                action_id(action),
            )
        }],
        TrayItem::Checked {
            label,
            checked,
            enabled,
            action,
        } => vec![Entry {
            enabled: *enabled,
            checked: *checked,
            label: Some(*label),
            action: Some(action.clone()),
            ..line(
                Kind::Check,
                tray_text(*label, lang).to_string(),
                action_id(action),
            )
        }],
        TrayItem::Models {
            entries: models,
            names,
            enabled,
        } => model_rows(models, names, *enabled, lang),
    }
}

/// An entry that answers nothing yet: the three fields every kind has, the rest at rest.
fn line(kind: Kind, text: String, id: String) -> Entry {
    Entry {
        kind,
        text,
        enabled: false,
        checked: false,
        id,
        label: None,
        action: None,
    }
}

/// The model list of the tray: the header of the submenu, then one row per model, each of which
/// starts that model. A row's words are the model's name where the catalog gives it one, else its
/// key; the key is the data the click answers with.
fn model_rows(
    models: &[(String, bool)],
    names: &BTreeMap<String, String>,
    enabled: bool,
    lang: Lang,
) -> Vec<Entry> {
    let header = Entry {
        enabled,
        label: Some(TrayLabel::Models),
        ..line(
            Kind::Submenu,
            tray_text(TrayLabel::Models, lang).to_string(),
            entry_id(TrayLabel::Models, None),
        )
    };
    let rows = models.iter().map(|(key, selected)| Entry {
        enabled,
        checked: *selected,
        action: Some(TrayAction::Start { model: key.clone() }),
        ..line(
            Kind::Check,
            names.get(key).unwrap_or(key).clone(),
            entry_id(TrayLabel::StartModel, Some(key)),
        )
    });
    std::iter::once(header).chain(rows).collect()
}

/// The action a click on `id` asks for, read from the state the menu was built from: the model keys
/// are data, not ids the shell invents.
pub(crate) fn action_of(state: &TrayState, id: &str) -> Option<TrayAction> {
    entries(state, Lang::En)
        .into_iter()
        .find(|entry| entry.id == id)
        .and_then(|entry| entry.action)
}

/// The picture of one state: the committed icon of `assets/tray/`, at 32 px.
pub(crate) fn tray_image(icon: IconState) -> Image<'static> {
    match icon {
        IconState::Idle => include_image!("../../assets/tray/idle-32.png"),
        IconState::Loading => include_image!("../../assets/tray/loading-32.png"),
        IconState::Ready => include_image!("../../assets/tray/ready-32.png"),
        IconState::Sleeping => include_image!("../../assets/tray/sleeping-32.png"),
        IconState::Lent => include_image!("../../assets/tray/lent-32.png"),
        IconState::Error => include_image!("../../assets/tray/error-32.png"),
        IconState::Gone => include_image!("../../assets/tray/gone-32.png"),
    }
}

/// The menu of the tray, in the language of the window.
fn build_menu<R: Runtime>(
    app: &AppHandle<R>,
    state: &TrayState,
    lang: Lang,
) -> Result<Menu<R>, ShellError> {
    let menu = Menu::new(app).map_err(ShellError::tray)?;
    let all = entries(state, lang);
    let mut rest = all.as_slice();
    while let Some((entry, after)) = rest.split_first() {
        if entry.kind == Kind::Submenu {
            let rows = after
                .iter()
                .take_while(|row| row.kind == Kind::Check && row.id.starts_with(MODEL))
                .count();
            let submenu = models_submenu(app, entry, &after[..rows])?;
            menu.append(&submenu).map_err(ShellError::tray)?;
            rest = &after[rows..];
        } else {
            menu.append(&plain_item(app, entry)?)
                .map_err(ShellError::tray)?;
            rest = after;
        }
    }
    Ok(menu)
}

/// The list of models: a submenu with one check item per model.
fn models_submenu<R: Runtime>(
    app: &AppHandle<R>,
    header: &Entry,
    rows: &[Entry],
) -> Result<Submenu<R>, ShellError> {
    let submenu = Submenu::with_id(app, MenuId::new(&header.id), &header.text, header.enabled)
        .map_err(ShellError::tray)?;
    for row in rows {
        submenu
            .append(&check_item(app, row)?)
            .map_err(ShellError::tray)?;
    }
    Ok(submenu)
}

fn check_item<R: Runtime>(
    app: &AppHandle<R>,
    entry: &Entry,
) -> Result<CheckMenuItem<R>, ShellError> {
    CheckMenuItem::with_id(
        app,
        MenuId::new(&entry.id),
        &entry.text,
        entry.enabled,
        entry.checked,
        None::<&str>,
    )
    .map_err(ShellError::tray)
}

/// One entry that is not the model list, as the toolkit object of its kind. An unchecked
/// "Start at login" is a check item too: a plain item would not show the box.
fn plain_item<R: Runtime>(
    app: &AppHandle<R>,
    entry: &Entry,
) -> Result<MenuItemKind<R>, ShellError> {
    Ok(match entry.kind {
        Kind::Separator => {
            MenuItemKind::Predefined(PredefinedMenuItem::separator(app).map_err(ShellError::tray)?)
        }
        Kind::Check => MenuItemKind::Check(check_item(app, entry)?),
        Kind::Info | Kind::Item | Kind::Submenu => MenuItemKind::MenuItem(
            MenuItem::with_id(
                app,
                MenuId::new(&entry.id),
                &entry.text,
                entry.enabled,
                None::<&str>,
            )
            .map_err(ShellError::tray)?,
        ),
    })
}

/// FNV-1a over `bytes`: a hash of the menu, not a fingerprint of anything.
fn fnv(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |word, byte| {
        (word ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

/// The print of the icon: the state it shows.
fn icon_print(state: &TrayState) -> u64 {
    state.icon as u64
}

/// The print of the menu: every entry as the owner reads it, in the language they read it in. All
/// 64 bits are the menu's, so two menus that differ in any entry or in the language differ here.
pub(crate) fn menu_print(state: &TrayState, lang: Lang) -> u64 {
    fnv(format!("{lang:?}{:?}", entries(state, lang)).as_bytes())
}

/// What a state needs drawn again, against what was drawn last.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Redraw {
    /// The status line has other words.
    pub tooltip: bool,
    /// The picture changed.
    pub icon: bool,
    /// The menu changed.
    pub menu: bool,
}

/// The prints of what the toolkit shows now: an atom each, so the menu's hash keeps all its bits.
#[derive(Debug, Default)]
pub(crate) struct Seen {
    icon: AtomicU64,
    menu: AtomicU64,
    tooltip: AtomicU64,
}

impl Seen {
    /// Records the prints of `state` and says which part differs from the last ones.
    pub(crate) fn update(&self, state: &TrayState, lang: Lang) -> Redraw {
        let (icon, menu) = (icon_print(state), menu_print(state, lang));
        let words = fnv(tooltip(state, lang).as_bytes());
        Redraw {
            tooltip: self.tooltip.swap(words, Ordering::SeqCst) != words,
            icon: self.icon.swap(icon, Ordering::SeqCst) != icon,
            menu: self.menu.swap(menu, Ordering::SeqCst) != menu,
        }
    }

    /// The tooltip says something of its own now: the next refresh writes the status line again.
    fn forget_tooltip(&self) {
        self.tooltip.store(0, Ordering::SeqCst);
    }
}

/// The handler a click of the tray goes to: the id the entry answers under, and the empty id for a
/// click on the icon itself.
pub(crate) type Click<R> = Arc<dyn Fn(&AppHandle<R>, String) + Send + Sync>;

/// Whether a click on the icon is the one that opens the window: the left button, on release. Windows
/// reports every button and both edges as a click, and a right click opens the menu, not the window.
pub(crate) const fn opens_window(button: MouseButton, edge: MouseButtonState) -> bool {
    matches!((button, edge), (MouseButton::Left, MouseButtonState::Up))
}

/// What the shell asks of its tray, without the toolkit: the production tray is [`TrayHandle`], a
/// test hands one that records.
pub(crate) trait TrayView: Send + Sync {
    /// Follows a new state: the tooltip, the icon and the menu, each when it changed.
    fn refresh(&self, state: &TrayState, lang: Lang) -> Result<(), ShellError>;
    /// Draws the tooltip, the icon and the menu again, whatever the prints say.
    fn redraw(&self, state: &TrayState, lang: Lang) -> Result<(), ShellError>;
    /// Replaces the tooltip with `text` until the next refresh.
    fn say(&self, text: &str);
}

/// The tray of a run: the toolkit's icon, and the prints of what it shows.
pub(crate) struct TrayHandle<R: Runtime> {
    app: AppHandle<R>,
    icon: TrayIcon<R>,
    seen: Seen,
}

impl<R: Runtime> TrayView for TrayHandle<R> {
    fn refresh(&self, state: &TrayState, lang: Lang) -> Result<(), ShellError> {
        let redraw = self.seen.update(state, lang);
        if redraw.tooltip {
            self.icon
                .set_tooltip(Some(tooltip(state, lang)))
                .map_err(ShellError::tray)?;
        }
        if redraw.icon {
            self.set_picture(state)?;
        }
        if redraw.menu {
            self.set_menu(state, lang)?;
        }
        Ok(())
    }

    fn redraw(&self, state: &TrayState, lang: Lang) -> Result<(), ShellError> {
        self.seen.update(state, lang);
        self.icon
            .set_tooltip(Some(tooltip(state, lang)))
            .map_err(ShellError::tray)?;
        self.set_picture(state)?;
        self.set_menu(state, lang)
    }

    fn say(&self, text: &str) {
        self.seen.forget_tooltip();
        // best effort: a tray the toolkit will not tell leaves the window's countdown alone
        let _ = self.icon.set_tooltip(Some(text));
    }
}

impl<R: Runtime> TrayHandle<R> {
    fn set_picture(&self, state: &TrayState) -> Result<(), ShellError> {
        self.icon
            .set_icon(Some(tray_image(state.icon)))
            .map_err(ShellError::tray)
    }

    fn set_menu(&self, state: &TrayState, lang: Lang) -> Result<(), ShellError> {
        self.icon
            .set_menu(Some(build_menu(&self.app, state, lang)?))
            .map_err(ShellError::tray)
    }
}

/// The tray of a run: the icon of the state, its tooltip, its menu, and the handler a click on any
/// of them goes to. The handler is the shell's; this module only knows ids.
pub(crate) fn build<R: Runtime>(
    app: &AppHandle<R>,
    state: &TrayState,
    lang: Lang,
    on_click: &Click<R>,
) -> Result<TrayHandle<R>, ShellError> {
    let icon = TrayIconBuilder::with_id(format!("{ID}:main"))
        .icon(tray_image(state.icon))
        .tooltip(registered_tooltip(lang))
        .menu(&build_menu(app, state, lang)?)
        .show_menu_on_left_click(false)
        .on_menu_event({
            let on_click = Arc::clone(on_click);
            move |app, event| on_click(app, event.id().as_ref().to_string())
        })
        .on_tray_icon_event({
            let on_click = Arc::clone(on_click);
            move |tray, event| {
                if let TrayIconEvent::Click {
                    button,
                    button_state,
                    ..
                } = event
                    && opens_window(button, button_state)
                {
                    on_click(tray.app_handle(), String::new());
                }
            }
        })
        .build(app)
        .map_err(ShellError::tray)?;
    icon.set_tooltip(Some(tooltip(state, lang)))
        .map_err(ShellError::tray)?;
    let handle = TrayHandle {
        app: app.clone(),
        icon,
        seen: Seen::default(),
    };
    handle.seen.update(state, lang);
    Ok(handle)
}

/// The tooltip the icon is registered with, before the live status is set. Windows 11 keeps the
/// first tooltip of a notification icon as its name and reads it out ahead of the live one (the
/// icon's UI Automation name), so a status written there goes stale at once and was read as
/// "daemon not running" beside the live line. The icon is registered under the app's
/// name alone, which never goes stale.
pub(crate) const fn registered_tooltip(lang: Lang) -> &'static str {
    title(lang)
}
