//! The render environment of the webview: the one probe that decides whether WebKitGTK has to be
//! told to stop using the DMABUF renderer and to composite on the CPU, and the only place in the
//! crate that writes the process environment.
//!
//! The finding this policy answers (the Tauri spike's C1, then T-09Y): with the proprietary NVIDIA
//! driver, WebKitGTK renders a blank window unless `WEBKIT_DISABLE_DMABUF_RENDERER=1` is in the
//! environment before any thread starts. The spike saw it under XWayland; T-09Y saw it on a native
//! Wayland session too, where `WEBKIT_DISABLE_COMPOSITING_MODE` made no difference. So the rule has
//! no session in it: the proprietary NVIDIA driver being loaded, or the project's own switch, asks
//! for the workaround whatever the windowing system is. A session on another driver keeps the
//! toolkit's defaults, which is the compositor's fast path.
//!
//! The probe is a function of an environment it is handed, so a test runs the whole table without
//! touching the real process environment (rule 16). [`set_env_at_startup`] is the crate's one
//! `std::env::set_var` — `unsafe` since Rust 2024 — and `platform` is the module allowed to write
//! it (rule 4). It belongs to a shell's startup, on the thread that has not spawned another yet,
//! and [`apply_webkit_render_environment`] checks that: a process with a second thread is refused
//! with [`RenderError::NotSingleThreaded`] and its environment is left alone.
//! The blank-window failure is a fact of a Linux webview: on another system the driver probe
//! answers that there is nothing to work around.
//!
//! The second finding (T-09K): the normal state of this product is a card that is nearly full — the
//! model holds 30.6 of 32.6 GB — and a webview that composites on the GPU wants a few hundred
//! megabytes of the last gigabyte, or two. Under that pressure the window glitched. WebKitGTK
//! composites on the CPU with `WEBKIT_DISABLE_COMPOSITING_MODE=1`, and the policy asks for that
//! whenever the proprietary NVIDIA driver is loaded, in any session. It is a default and not a
//! reading of the free memory at the start, for two reasons: the shell lives all day in the tray
//! and starts with the session while the card is idle, so the free memory at its start says nothing
//! about the free memory when the model has loaded; and WebKit reads the variable once, when its
//! web process starts. `docs/configuration.md` gives the measurements. A value the person set
//! always wins: a variable that is already in the environment is never overwritten, and
//! `WEBKIT_DISABLE_COMPOSITING_MODE=0` is the way to ask for the GPU back.

// The driver probe of the system whose webview can have it.
#[cfg(target_os = "linux")]
use std::path::Path;

/// The variable WebKitGTK reads to leave the DMABUF renderer alone. A shell names it in the words
/// it shows for a blank window; the value it sets is `1`.
pub const DMABUF_ENV: &str = "WEBKIT_DISABLE_DMABUF_RENDERER";
/// The variable WebKitGTK reads to composite on the CPU instead of the GPU. The value the policy
/// sets is `1`; the toolkit reads `0` as "keep the GPU".
pub const COMPOSITING_ENV: &str = "WEBKIT_DISABLE_COMPOSITING_MODE";
/// The project's own switch: `1` forces both workarounds for a session the probe reads wrong.
pub const SAFE_RENDER_ENV: &str = "INFERENCE_BRAIN_DESKTOP_SAFE_RENDER";
/// The value that turns a switch on.
const ON: &str = "1";
/// Why a variable was set when the project's own switch asked for it.
const FORCED: &str = "forced by INFERENCE_BRAIN_DESKTOP_SAFE_RENDER=1";
/// The line of a session that needs nothing. Only Linux probes the driver: elsewhere the webview is
/// not WebKitGTK and the probe answers "nothing to work around" without looking, so the line says
/// that and not that the machine has no NVIDIA driver (WIN-180).
const UNTOUCHED: &str = if cfg!(target_os = "linux") {
    "render: the toolkit's defaults (no NVIDIA driver, nothing forced)"
} else {
    "render: the toolkit's defaults (the webview is not WebKitGTK, nothing to work around)"
};
/// The file the proprietary NVIDIA driver leaves behind while it is loaded.
#[cfg(target_os = "linux")]
const NVIDIA_DRIVER: &str = "/proc/driver/nvidia/version";
/// The threads of this process, one entry each.
#[cfg(target_os = "linux")]
const TASKS: &str = "/proc/self/task";

/// The facts the render policy reads. A shell that wants the policy of its own session asks for
/// it; a shell that wants to test a row hands it one ([`crate::desktop`] names this type,
/// [`crate::desktop::webkit_dmabuf_workaround_needed_in`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RenderEnv {
    /// `INFERENCE_BRAIN_DESKTOP_SAFE_RENDER=1`.
    pub safe_render: bool,
    /// The proprietary NVIDIA driver is loaded.
    pub nvidia: bool,
    /// `WEBKIT_DISABLE_DMABUF_RENDERER` is in the environment, with any value: the person chose.
    pub dmabuf_chosen: bool,
    /// `WEBKIT_DISABLE_COMPOSITING_MODE` is in the environment, with any value: the person chose.
    pub compositing_chosen: bool,
}

impl RenderEnv {
    /// The environment of this process, with the driver of the machine it runs on.
    pub(crate) fn of_process() -> Self {
        Self {
            safe_render: variable(SAFE_RENDER_ENV).as_deref() == Some(ON),
            nvidia: nvidia_driver_loaded(),
            dmabuf_chosen: std::env::var_os(DMABUF_ENV).is_some(),
            compositing_chosen: std::env::var_os(COMPOSITING_ENV).is_some(),
        }
    }
}

/// The policy, for an environment given: the project's own switch, or the proprietary NVIDIA driver
/// in any session. It asks for both workarounds at once, the DMABUF renderer and the CPU compositor.
pub(crate) fn needed_in(env: &RenderEnv) -> bool {
    env.safe_render || env.nvidia
}

/// Whether this process must set the variable: the driver it has, and the project's switch.
pub(crate) fn webkit_dmabuf_workaround_needed() -> bool {
    needed_in(&RenderEnv::of_process())
}

/// Why the render environment was not applied.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub(crate) enum RenderError {
    /// The process had started threads: setting a variable then races with their reads.
    #[error(
        "the render environment can only be set before any thread starts, and {threads} are running"
    )]
    NotSingleThreaded {
        /// How many threads the process had.
        threads: usize,
    },
}

/// What the policy did about one variable.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Setting {
    /// The session needs nothing: the toolkit's own default stands.
    Untouched,
    /// The policy put `1` in the environment.
    Set,
    /// The policy would have put `1` there, and the person's own value stands.
    Chosen,
}

/// What the render policy decided for one session: the line a shell logs, and the writes it makes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RenderDecision {
    /// `WEBKIT_DISABLE_DMABUF_RENDERER`.
    pub dmabuf: Setting,
    /// `WEBKIT_DISABLE_COMPOSITING_MODE`.
    pub compositing: Setting,
    /// Why the variables were asked for: the project's own switch outranks the driver.
    forced: bool,
}

impl RenderDecision {
    /// The decision in one line, for a log: each variable the policy cared about, what became of
    /// it and why.
    pub fn line(&self) -> String {
        let (compositing_reason, dmabuf_reason) = if self.forced {
            (FORCED, FORCED)
        } else {
            (
                "NVIDIA driver: the card belongs to the model",
                "NVIDIA driver: the DMABUF renderer paints a blank window",
            )
        };
        let parts = [
            describe(COMPOSITING_ENV, self.compositing, compositing_reason),
            describe(DMABUF_ENV, self.dmabuf, dmabuf_reason),
        ];
        let told: Vec<String> = parts.into_iter().flatten().collect();
        if told.is_empty() {
            UNTOUCHED.to_owned()
        } else {
            format!("render: {}", told.join("; "))
        }
    }
}

/// One variable's part of the line; nothing for a variable the policy left alone.
fn describe(name: &str, setting: Setting, reason: &str) -> Option<String> {
    match setting {
        Setting::Untouched => None,
        Setting::Set => Some(format!("{name}=1 ({reason})")),
        Setting::Chosen => Some(format!("{name} left as set in the environment")),
    }
}

/// What a variable the policy asks for becomes: the person's own value wins when there is one.
const fn asked(chosen: bool) -> Setting {
    if chosen {
        Setting::Chosen
    } else {
        Setting::Set
    }
}

/// The policy for an environment given, with the person's own values respected: the two variables
/// are asked for together, and each one the person already set stands as it is.
pub(crate) fn decide(env: &RenderEnv) -> RenderDecision {
    let wanted = needed_in(env);
    RenderDecision {
        dmabuf: if wanted {
            asked(env.dmabuf_chosen)
        } else {
            Setting::Untouched
        },
        compositing: if wanted {
            asked(env.compositing_chosen)
        } else {
            Setting::Untouched
        },
        forced: env.safe_render,
    }
}

/// Applies the policy and says what it did: the variables it put in the environment, and the ones
/// the person had already chosen. Refused, without touching the environment, when the process
/// already has more than one thread.
pub(crate) fn apply_webkit_render_environment() -> Result<RenderDecision, RenderError> {
    require_single_thread(thread_count())?;
    let decision = decide(&RenderEnv::of_process());
    if decision.dmabuf == Setting::Set {
        set_env_at_startup(DMABUF_ENV, ON);
    }
    if decision.compositing == Setting::Set {
        set_env_at_startup(COMPOSITING_ENV, ON);
    }
    Ok(decision)
}

/// The threads of this process, when the system can say: Linux lists them as the tasks of
/// `/proc/self`. Elsewhere the answer is `None`, which the check lets through.
#[cfg(target_os = "linux")]
fn thread_count() -> Option<usize> {
    std::fs::read_dir(TASKS).ok().map(Iterator::count)
}

#[cfg(not(target_os = "linux"))]
fn thread_count() -> Option<usize> {
    None
}

/// The refusal for a process that has more than the thread that is calling.
fn require_single_thread(threads: Option<usize>) -> Result<(), RenderError> {
    match threads {
        Some(threads) if threads > 1 => Err(RenderError::NotSingleThreaded { threads }),
        _ => Ok(()),
    }
}

/// The crate's one write of the process environment, for the startup of a shell.
pub(crate) fn set_env_at_startup(name: &str, value: &str) {
    // SAFETY: the caller is a shell's own startup, on its main thread, before it has spawned a
    // window, a poller or a worker, so no other thread is reading the environment while this
    // writes it.
    unsafe { std::env::set_var(name, value) };
}

/// One variable of the process environment, as text; unset answers `None`.
fn variable(name: &str) -> Option<String> {
    std::env::var(name).ok()
}

/// The proprietary NVIDIA driver, on the system whose webview can have it.
#[cfg(target_os = "linux")]
fn nvidia_driver_loaded() -> bool {
    Path::new(NVIDIA_DRIVER).is_file()
}

#[cfg(not(target_os = "linux"))]
fn nvidia_driver_loaded() -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The driver a row of the table assumes.
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Driver {
        Nvidia,
        Other,
    }

    /// One row of the policy table: the driver, and the project's switch.
    fn env(driver: Driver, safe: bool) -> RenderEnv {
        RenderEnv {
            safe_render: safe,
            nvidia: driver == Driver::Nvidia,
            dmabuf_chosen: false,
            compositing_chosen: false,
        }
    }

    #[test]
    fn the_render_policy_table() {
        // the proprietary driver: the workaround, in every session type (T-09Y: native Wayland
        // renders blank without it too, so the table has no session column)
        assert!(needed_in(&env(Driver::Nvidia, false)));
        // another driver keeps the toolkit's defaults, and its fast path
        assert!(!needed_in(&env(Driver::Other, false)));
        // the project's own switch forces it, whatever the driver says
        assert!(needed_in(&env(Driver::Other, true)));
        assert!(needed_in(&env(Driver::Nvidia, true)));
        // nothing known at all (a headless run, another system): nothing to work around
        assert!(!needed_in(&RenderEnv::default()));
    }

    #[test]
    fn the_nvidia_driver_sets_both_variables_whatever_the_session() {
        // the decision is a function of the facts above and of nothing in the session: a native
        // Wayland window, an XWayland one and a plain X server all get the same two writes
        let decision = decide(&env(Driver::Nvidia, false));
        assert_eq!(decision.dmabuf, Setting::Set);
        assert_eq!(decision.compositing, Setting::Set);
    }

    #[test]
    fn the_environment_is_only_set_before_the_first_extra_thread() {
        assert_eq!(require_single_thread(Some(1)), Ok(()));
        assert_eq!(require_single_thread(None), Ok(()));
        assert_eq!(
            require_single_thread(Some(3)),
            Err(RenderError::NotSingleThreaded { threads: 3 })
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn this_process_can_count_its_threads() {
        let threads = thread_count().expect("/proc lists the tasks of the process");
        assert!(threads >= 1);
        // the test harness runs tests on threads of their own: the check refuses here, and a
        // refusal leaves the environment alone
        let before = std::env::var_os(DMABUF_ENV);
        if threads > 1 {
            assert!(apply_webkit_render_environment().is_err());
        }
        assert_eq!(std::env::var_os(DMABUF_ENV), before);
    }

    #[test]
    fn the_variables_the_policy_names_are_the_ones_the_webview_and_the_docs_use() {
        assert_eq!(DMABUF_ENV, "WEBKIT_DISABLE_DMABUF_RENDERER");
        assert_eq!(COMPOSITING_ENV, "WEBKIT_DISABLE_COMPOSITING_MODE");
        assert_eq!(SAFE_RENDER_ENV, "INFERENCE_BRAIN_DESKTOP_SAFE_RENDER");
    }

    #[test]
    fn another_driver_keeps_the_toolkits_defaults_unless_the_switch_forces_it() {
        let other = env(Driver::Other, false);
        assert_eq!(decide(&other).compositing, Setting::Untouched);
        assert_eq!(decide(&other).dmabuf, Setting::Untouched);
        assert_eq!(decide(&other).line(), UNTOUCHED);
        // only the system that probes the driver says it found none
        assert_eq!(
            decide(&other).line().contains("NVIDIA"),
            cfg!(target_os = "linux")
        );
        let decision = decide(&env(Driver::Other, true));
        assert_eq!(decision.compositing, Setting::Set);
        assert_eq!(decision.dmabuf, Setting::Set);
        assert!(
            decision
                .line()
                .contains("INFERENCE_BRAIN_DESKTOP_SAFE_RENDER=1"),
            "{}",
            decision.line()
        );
    }

    #[test]
    fn a_value_the_person_set_wins_and_is_never_overwritten() {
        let mut mine = env(Driver::Nvidia, false);
        mine.compositing_chosen = true;
        mine.dmabuf_chosen = true;
        let decision = decide(&mine);
        assert_eq!(decision.compositing, Setting::Chosen);
        assert_eq!(decision.dmabuf, Setting::Chosen);
        let line = decision.line();
        assert!(
            line.contains("WEBKIT_DISABLE_COMPOSITING_MODE left as set"),
            "{line}"
        );
        assert!(
            line.contains("WEBKIT_DISABLE_DMABUF_RENDERER left as set"),
            "{line}"
        );
        assert!(!line.contains("=1"), "nothing was set: {line}");
        // a variable set to `0` is a choice too: it is how the GPU is asked for back
        let mut gpu = env(Driver::Nvidia, false);
        gpu.compositing_chosen = true;
        assert_eq!(decide(&gpu).compositing, Setting::Chosen);
        assert_eq!(
            decide(&gpu).dmabuf,
            Setting::Set,
            "each variable is judged on its own"
        );
        // the person's value outranks the project's switch as well
        let mut forced = env(Driver::Other, true);
        forced.dmabuf_chosen = true;
        assert_eq!(decide(&forced).dmabuf, Setting::Chosen);
        assert_eq!(decide(&forced).compositing, Setting::Set);
    }

    #[test]
    fn the_decision_is_one_line_that_names_what_was_set_and_why() {
        let line = decide(&env(Driver::Nvidia, false)).line();
        assert!(!line.contains('\n'), "{line}");
        assert_eq!(
            line,
            "render: WEBKIT_DISABLE_COMPOSITING_MODE=1 (NVIDIA driver: the card belongs to the \
             model); WEBKIT_DISABLE_DMABUF_RENDERER=1 (NVIDIA driver: the DMABUF renderer paints \
             a blank window)"
        );
    }

    #[test]
    fn the_switch_names_itself_for_both_variables_in_the_line() {
        let line = decide(&env(Driver::Other, true)).line();
        assert_eq!(
            line,
            "render: WEBKIT_DISABLE_COMPOSITING_MODE=1 (forced by \
             INFERENCE_BRAIN_DESKTOP_SAFE_RENDER=1); WEBKIT_DISABLE_DMABUF_RENDERER=1 (forced by \
             INFERENCE_BRAIN_DESKTOP_SAFE_RENDER=1)"
        );
    }
}
