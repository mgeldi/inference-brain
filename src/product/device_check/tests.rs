//! The listing of devices a build prints, read; and the check asked of fake programs: what is
//! kept when a build lists a card, lists none, does not know the option, fails or hangs, and that
//! nothing is run while a model serves.
use super::*;
use crate::testkit::TempDir;

const WITH_CARD: &str = "ggml_cuda_init: found 1 CUDA devices (Total VRAM: 32606 MiB):\n  Device 0: NVIDIA GeForce RTX 5090, compute capability 12.0, VMM: yes, VRAM: 32606 MiB\nload_backend: loaded CUDA backend from /x/libggml-cuda.so\nload_backend: loaded CPU backend from /x/libggml-cpu-zen4.so\nAvailable devices:\n  CUDA0: NVIDIA GeForce RTX 5090 (32606 MiB, 31834 MiB free)\n";

const WITHOUT_CARD: &str =
    "load_backend: loaded CPU backend from /x/libggml-cpu-zen4.so\nAvailable devices:\n  (none)\n";

#[test]
fn a_listing_with_a_card_says_so_and_names_it() {
    let check = parse(WITH_CARD).expect("a listing");
    assert!(check.gpu);
    assert_eq!(check.devices, ["CUDA0"]);
}

#[test]
fn a_listing_with_no_device_is_a_check_that_found_no_card() {
    assert_eq!(
        parse(WITHOUT_CARD),
        Some(DeviceCheck {
            gpu: false,
            devices: Vec::new()
        })
    );
    // The processor is a device of some builds; it is not a card.
    let cpu = parse("Available devices:\n  CPU0: AMD Ryzen (65536 MiB)\n").expect("a listing");
    assert!(!cpu.gpu);
    assert_eq!(cpu.devices, ["CPU0"]);
}

#[test]
fn several_devices_are_kept_in_the_order_of_the_listing() {
    let check = parse("Available devices:\n  Vulkan0: A (1 MiB)\n  Vulkan1: B (2 MiB)\n").unwrap();
    assert!(check.gpu);
    assert_eq!(check.devices, ["Vulkan0", "Vulkan1"]);
}

#[test]
fn text_that_is_no_listing_is_no_check() {
    for text in [
        "",
        "usage: llama-server [options]\n",
        "error: unknown argument: --list-devices\n",
        "  CUDA0: a line of a listing without its header\n",
    ] {
        assert_eq!(parse(text), None, "{text:?}");
    }
}

#[test]
fn only_lines_with_a_device_id_count() {
    let check = parse(
        "Available devices:\n  CUDA0: ok (1 MiB)\n  Device 1: not an id\n  : empty\n  0: no letters\n  CUDA: no number\n  cuda2x: trailing\n",
    )
    .unwrap();
    assert_eq!(check.devices, ["CUDA0"]);
}

#[test]
fn a_check_is_kept_beside_the_build_and_read_back() {
    let tmp = TempDir::new("device-check-file");
    assert_eq!(read(tmp.path()), None, "no file, no check");
    let check = DeviceCheck {
        gpu: true,
        devices: vec!["CUDA0".into()],
    };

    write(tmp.path(), &check).unwrap();

    assert_eq!(read(tmp.path()), Some(check));
    tmp.write(FILE, b"{ not a check");
    assert_eq!(read(tmp.path()), None);
}

#[cfg(unix)]
mod programs {
    use super::*;
    use crate::backends::builds::{ProbeCtx, SystemProbeHost};
    use crate::testkit::backend::write_fake_server;
    use std::path::PathBuf;

    /// A fake `llama-server` that records that it was run and prints `script`'s answer.
    fn fake(tmp: &TempDir, body: &str) -> PathBuf {
        let program = tmp.join("llama-server");
        write_fake_server(
            &program,
            &format!(
                "#!/bin/sh\necho ran >> '{}'\n{body}",
                tmp.join("ran").display()
            ),
        );
        program
    }

    fn times_run(tmp: &TempDir) -> usize {
        std::fs::read_to_string(tmp.join("ran")).map_or(0, |text| text.lines().count())
    }

    fn ask(program: &Path, serving: bool) -> Option<DeviceCheck> {
        probe(&SystemProbeHost, &ProbeCtx::new(move || serving), program)
    }

    #[test]
    fn a_build_that_lists_a_card_is_asked_once_with_the_option_and_nothing_else() {
        let tmp = TempDir::new("device-check-card");
        // Answers only to the one option; anything else is an error.
        let program = fake(
            &tmp,
            &format!(
                "[ \"$#\" = 1 ] && [ \"$1\" = \"--list-devices\" ] || exit 2\ncat <<'EOF'\n{WITH_CARD}EOF\n"
            ),
        );

        let check = ask(&program, false).expect("a check");

        assert!(check.gpu);
        assert_eq!(check.devices, ["CUDA0"]);
        assert_eq!(times_run(&tmp), 1);
    }

    #[test]
    fn the_listing_may_come_on_the_error_stream() {
        let tmp = TempDir::new("device-check-stderr");
        let program = fake(
            &tmp,
            "echo 'Available devices:' >&2\necho '  Vulkan0: A (1 MiB)' >&2\n",
        );

        let check = ask(&program, false).expect("a check");

        assert_eq!(check.devices, ["Vulkan0"]);
    }

    #[test]
    fn a_build_with_no_backend_loaded_is_a_check_that_found_no_card() {
        let tmp = TempDir::new("device-check-none");
        let program = fake(&tmp, &format!("cat <<'EOF'\n{WITHOUT_CARD}EOF\n"));

        let check = ask(&program, false).expect("a check");

        assert!(!check.gpu, "{check:?}");
    }

    #[test]
    fn a_program_that_does_not_know_the_option_or_fails_leaves_no_check() {
        let tmp = TempDir::new("device-check-fails");
        for body in [
            "echo 'error: unknown argument: --list-devices'\nexit 1\n",
            "echo 'Available devices:'\nexit 3\n",
            "echo 'nothing like a listing'\n",
            "",
        ] {
            let program = fake(&tmp, body);
            assert_eq!(ask(&program, false), None, "{body:?}");
        }
    }

    #[test]
    fn a_program_that_is_not_there_leaves_no_check() {
        let tmp = TempDir::new("device-check-missing");
        assert_eq!(ask(&tmp.join("no-such-server"), false), None);
    }

    #[test]
    fn nothing_is_run_while_a_model_serves() {
        let tmp = TempDir::new("device-check-serving");
        let program = fake(&tmp, &format!("cat <<'EOF'\n{WITH_CARD}EOF\n"));

        assert_eq!(ask(&program, true), None);

        assert_eq!(
            times_run(&tmp),
            0,
            "a CUDA context is not made next to a model"
        );
        assert!(
            ask(&program, false).is_some(),
            "the same build answers when none serves"
        );
    }
}
