//! The guided route against canned `wsl.exe` text and canned hardware: how the list is read, which
//! steps count as seen, and that a reader that fails leaves the step open. Nothing here runs
//! `wsl.exe`.

use super::guided::{self, Distribution, WslError, steps};
use super::tests::ListedWsl;
use super::*;

const ENGLISH: &str = "  NAME              STATE           VERSION\n\
                       * Ubuntu-24.04      Running         2\n\
                         docker-desktop    Stopped         2\n\
                         Debian            Stopped         1\n";

const GERMAN: &str = "  NAME            STATUS          VERSION\r\n\
                      * Ubuntu          Wird ausgeführt 2\r\n";

fn distribution(name: &str, version: u8) -> Distribution {
    Distribution {
        name: name.to_owned(),
        version,
    }
}

#[test]
fn the_list_is_read_by_position_so_the_header_may_be_in_any_language() {
    assert_eq!(
        guided::parse(ENGLISH),
        [
            distribution("Ubuntu-24.04", 2),
            distribution("docker-desktop", 2),
            distribution("Debian", 1),
        ]
    );
    assert_eq!(guided::parse(GERMAN), [distribution("Ubuntu", 2)]);
}

#[test]
fn text_with_no_distribution_in_it_lists_none() {
    for text in [
        "",
        "\n\n",
        "Windows Subsystem for Linux has no installed distributions.\n",
        "Windows Subsystem for Linux has no installed distributions.\r\nUse 'wsl.exe --list --online' to list available distributions.\r\n",
    ] {
        assert!(guided::parse(text).is_empty(), "{text:?}");
    }
}

#[test]
fn a_byte_order_mark_does_not_hide_the_header() {
    let text = format!("\u{feff}{ENGLISH}");
    assert_eq!(guided::parse(&text).len(), 3);
}

fn wsl_of(list: Result<Vec<Distribution>, ()>) -> GuidedStep {
    let setup = steps("pip install x", "1.0", &ListedWsl(list));
    setup.steps.into_iter().next().expect("the first step")
}

#[test]
fn the_wsl_step_is_done_for_a_wsl2_distribution_that_is_not_dockers() {
    let step = wsl_of(Ok(guided::parse(ENGLISH)));
    assert_eq!(step.id, StepId::Wsl);
    assert!(step.done);
    assert_eq!(step.found.as_deref(), Some("WSL 2 with Ubuntu-24.04"));
}

#[test]
fn a_wsl1_distribution_dockers_own_and_a_failed_listing_leave_the_step_open() {
    for read in [
        Ok(vec![distribution("Debian", 1)]),
        Ok(vec![
            distribution("docker-desktop", 2),
            distribution("docker-desktop-data", 2),
        ]),
        Ok(Vec::new()),
        Err(()),
    ] {
        let step = wsl_of(read.clone());
        assert!(!step.done && step.found.is_none(), "{read:?}: {step:?}");
    }
}

#[test]
fn only_a_gpu_observed_inside_the_selected_wsl2_distribution_completes_the_step() {
    struct SeenInWsl;
    impl WslReader for SeenInWsl {
        fn distributions(&self) -> Result<Vec<Distribution>, WslError> {
            Ok(guided::parse(ENGLISH))
        }
        fn gpu(&self, entry: &Distribution) -> Option<String> {
            assert_eq!(entry, &distribution("Ubuntu-24.04", 2));
            Some("NVIDIA GeForce RTX 5090, driver 581.42".to_owned())
        }
    }
    let setup = steps("c", "1.0", &SeenInWsl);
    assert!(setup.steps[1].done);
    assert_eq!(
        setup.steps[1].found.as_deref(),
        Some("NVIDIA GeForce RTX 5090, driver 581.42")
    );
    let absent = steps("c", "1.0", &ListedWsl(Ok(Vec::new())));
    assert!(!absent.steps[1].done);
}

#[test]
fn the_install_and_validation_steps_are_never_reported_done() {
    let setup = steps(
        "pip install vllm==0.29.0",
        "0.29.0",
        &ListedWsl(Ok(vec![distribution("Ubuntu", 2)])),
    );
    let ids: Vec<StepId> = setup.steps.iter().map(|step| step.id).collect();
    assert_eq!(
        ids,
        [StepId::Wsl, StepId::Gpu, StepId::Install, StepId::Check]
    );
    for step in &setup.steps[2..] {
        assert!(!step.done && step.found.is_none(), "{step:?}");
    }
    assert_eq!(setup.command.as_deref(), Some("pip install vllm==0.29.0"));
    assert_eq!(setup.version.as_deref(), Some("0.29.0"));
}

#[test]
fn utf16_text_from_an_older_wsl_exe_is_read_like_utf8() {
    let utf16: Vec<u8> = "  NAME STATE VERSION\r\n* Ubuntu Running 2\r\n"
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect();
    assert!(utf16.contains(&0), "the fixture is UTF-16");
    assert_eq!(
        guided::parse(&guided::decode(&utf16)),
        [distribution("Ubuntu", 2)]
    );
}

#[test]
fn a_refusal_and_a_failed_run_are_typed_and_say_what_happened() {
    let refused = WslError::Refused { code: Some(1) };
    assert_eq!(
        refused.to_string(),
        "wsl.exe refused to list distributions (exit code Some(1))"
    );
    let run = WslError::Run {
        source: std::io::Error::from(std::io::ErrorKind::NotFound),
    };
    assert!(
        run.to_string().starts_with("wsl.exe could not be read: "),
        "{run}"
    );
}
