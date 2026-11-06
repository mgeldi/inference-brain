//! The options of the desktop core are built the way the shell's own crate builds them: from
//! another crate, with struct update syntax over the defaults.

use inference_brain::desktop::DesktopOptions;

#[test]
fn another_crate_can_override_one_option_and_keep_the_defaults() {
    let options = DesktopOptions {
        attach_only: true,
        ..DesktopOptions::default()
    };
    assert!(options.attach_only);
    assert!(!options.autostart_launch);
    assert!(options.app_config.is_none() && options.control_binary.is_none());
    assert!(
        options.state_dir.is_none()
            && options.data_root.is_none()
            && options.autostart_dir.is_none()
    );
}

#[test]
fn another_crate_can_name_the_directories_of_a_run() {
    let options = DesktopOptions {
        state_dir: Some("/opt/example/state".into()),
        data_root: Some("/opt/example/data".into()),
        autostart_dir: Some("/opt/example/autostart".into()),
        ..DesktopOptions::default()
    };
    assert_eq!(
        options.state_dir.as_deref(),
        Some(std::path::Path::new("/opt/example/state"))
    );
    assert!(options.app_config.is_none());
}
