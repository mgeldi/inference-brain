//! The product's one-time look at the installed cards runs the `nvidia-smi` it found through the
//! bounded helper runner: it answers with what that program prints, asks again without the
//! compute-capability column of a driver that refuses it, and gives up on one that never answers.
use super::*;
use crate::testkit::backend::write_fake_server;
use crate::testkit::{PATIENCE, TempDir};
use std::path::Path;

#[test]
fn the_inventory_is_what_the_named_nvidia_smi_prints_for_the_card_query() {
    let temp = TempDir::new("gpu-inventory");
    let arguments = temp.join("arguments");
    let program = temp.join("nvidia-smi");
    write_fake_server(
        &program,
        &format!(
            "#!/usr/bin/env bash\necho \"$@\" >> '{}'\necho 'NVIDIA RTX, 32768, 570.1, 12.0'\n",
            arguments.display()
        ),
    );

    let csv = inventory_csv(&program).unwrap();

    assert_eq!(csv, "NVIDIA RTX, 32768, 570.1, 12.0\n");
    assert_eq!(
        std::fs::read_to_string(&arguments).unwrap(),
        "--query-gpu=name,memory.total,driver_version,compute_cap --format=csv,noheader,nounits\n",
        "one question, with the capability column"
    );
}

/// An `nvidia-smi` that refuses a query naming `compute_cap` as an old driver does (exit status 2
/// and a message on stderr) and answers the same query without it.
fn old_nvidia_smi(program: &Path, arguments: &Path) {
    write_fake_server(
        program,
        &format!(
            "#!/usr/bin/env bash\necho \"$@\" >> '{}'\n\
             case \"$*\" in\n\
             *compute_cap*) echo 'Field \"compute_cap\" is not a valid field to query.' >&2; exit 2;;\n\
             esac\n\
             echo 'NVIDIA GTX, 8192, 470.1'\n",
            arguments.display()
        ),
    );
}

#[test]
fn a_driver_without_the_capability_column_is_asked_again_without_it() {
    let temp = TempDir::new("gpu-inventory");
    let arguments = temp.join("arguments");
    let program = temp.join("nvidia-smi");
    old_nvidia_smi(&program, &arguments);

    let csv = inventory_csv(&program).unwrap();

    assert_eq!(csv, "NVIDIA GTX, 8192, 470.1\n");
    assert_eq!(
        std::fs::read_to_string(&arguments).unwrap(),
        "--query-gpu=name,memory.total,driver_version,compute_cap --format=csv,noheader,nounits\n\
         --query-gpu=name,memory.total,driver_version --format=csv,noheader,nounits\n"
    );
}

#[test]
fn a_driver_that_fails_both_questions_is_the_error_of_the_second() {
    let temp = TempDir::new("gpu-inventory");
    let program = temp.join("nvidia-smi");
    write_fake_server(
        &program,
        "#!/usr/bin/env bash\necho 'NVIDIA-SMI has failed' >&2\nexit 9\n",
    );

    let error = inventory_csv(&program).unwrap_err();

    assert!(
        matches!(&error, GpuError::Failed(text) if text == "NVIDIA-SMI has failed"),
        "{error}"
    );
}

#[test]
fn an_inventory_program_that_cannot_run_is_an_error_and_not_a_hang() {
    let temp = TempDir::new("gpu-inventory");

    let error = inventory_csv(&temp.join("no-such-nvidia-smi")).unwrap_err();

    assert!(matches!(error, GpuError::Spawn(_)), "{error}");
}

#[test]
fn an_nvidia_smi_that_never_answers_is_given_up_on_at_its_deadline() {
    let temp = TempDir::new("gpu-inventory");
    let program = temp.join("nvidia-smi");
    // The helper outlives PATIENCE, so returning within it proves the runner did not wait for it.
    write_fake_server(&program, "#!/usr/bin/env bash\nexec sleep 120\n");
    let started = Instant::now();

    let error =
        run_nvidia_smi_at(program.as_os_str(), &[], Duration::from_millis(300)).unwrap_err();

    assert!(
        matches!(error, GpuError::TimedOut { timeout } if timeout == Duration::from_millis(300)),
        "{error}"
    );
    assert!(started.elapsed() < PATIENCE);
}
