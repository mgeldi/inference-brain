//! The shell's startup facts: the flags it takes and the render policy it applies before any
//! thread starts.

use inference_brain::desktop::{RenderEnv, webkit_dmabuf_workaround_needed_in};

use super::Flags;

#[test]
fn dmabuf_env_policy_table() {
    let driver = |nvidia: bool| RenderEnv {
        nvidia,
        ..Default::default()
    };

    let rows = [
        // T-09Y: the proprietary driver renders blank on native Wayland as well as under XWayland,
        // so the session is not a fact of the table
        ("the NVIDIA driver, any session", driver(true), true),
        ("any other driver", driver(false), false),
        (
            "the project's own safe-render switch",
            RenderEnv {
                safe_render: true,
                ..Default::default()
            },
            true,
        ),
        (
            "no driver and nothing forced (a headless run)",
            RenderEnv::default(),
            false,
        ),
    ];

    for (what, env, want) in rows {
        assert_eq!(
            webkit_dmabuf_workaround_needed_in(&env),
            want,
            "the render policy reads `{what}` wrong"
        );
    }
}

#[test]
fn the_escape_hatch_the_docs_name_is_the_variable_the_shell_sets() {
    assert_eq!(
        super::DMABUF_VARIABLE,
        "WEBKIT_DISABLE_DMABUF_RENDERER",
        "the documented escape hatch is the variable the shell sets"
    );
    assert_eq!(
        super::SAFE_RENDER_VARIABLE,
        "INFERENCE_BRAIN_DESKTOP_SAFE_RENDER"
    );
}

#[test]
fn the_shell_flags_are_named_and_nothing_else_is_taken() {
    let flags = Flags::from_args(["--attach-only", "--no-window"].map(String::from).to_vec())
        .expect("the two flags of the smoke and the headless test");

    assert!(flags.attach_only && flags.no_window && !flags.autostart);

    let autostart = Flags::from_args(vec!["--autostart".to_string()]).expect("the session's flag");
    assert!(autostart.autostart && !autostart.attach_only && !autostart.no_window);

    let empty = Flags::from_args(Vec::new()).expect("a plain start takes no flag");
    assert!(
        !empty.attach_only && !empty.autostart && !empty.no_window,
        "the default start owns a daemon and shows a window"
    );

    let unknown = Flags::from_args(vec!["--no-tray".to_string()]);
    assert!(
        matches!(&unknown, Err(crate::commands::ShellError::UnknownArgument { argument })
            if argument == "--no-tray"),
        "a flag of the tray app is refused by name, not ignored: {unknown:?}"
    );
}
