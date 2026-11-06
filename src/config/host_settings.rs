//! What belongs to this machine and not to the catalog: the host settings. They come from the
//! `[settings]` table of the local overlay (`host_config`), never from the committed catalog, and
//! a backend adapter reads them to fill in what its launch leaves open.
//!
//! The GPU is the first: FreeToken is told which GPU to run on with `--gpu <index>` when the
//! overlay names one and no row, preset or request already carries `--gpu`. The thread counts
//! are the second: llama.cpp gets `-t` and `-tb` from the overlay, else one thread per physical
//! core. A raw `--gpu`, `-t` or `-tb` (or `--timeout`) in a row stays a raw argument: the host
//! setting only fills the gap. The memory level of a backend's systemd scope is the third: the
//! supervisor reads it when it puts a started backend in its scope.

/// The settings of this machine that launches draw on. `Default` leaves every one unset.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct HostSettings {
    /// The GPU index FreeToken runs on; `None` leaves the choice to the engine.
    pub(crate) gpu: Option<u32>,
    /// The threads llama.cpp generates with (`-t`); `None` takes one per physical core.
    pub(crate) threads: Option<u32>,
    /// The threads llama.cpp processes a prompt with (`-tb`); `None` takes the threads.
    pub(crate) threads_batch: Option<u32>,
    /// The memory level, in MiB, above which the kernel throttles each backend's systemd scope
    /// (`MemoryHigh`); `None` sets none (`platform::scope`).
    pub(crate) backend_memory_high_mib: Option<u64>,
}

impl HostSettings {
    /// The `-t` and `-tb` a launch gets when its arguments carry none: the configured values,
    /// else a thread per physical core (the batch follows the threads). `physical_cores` is asked
    /// only for the threads that no setting names; a host that does not say adds nothing, unless
    /// only the batch is configured, which then stands for both.
    pub(crate) fn thread_defaults(
        &self,
        physical_cores: impl FnOnce() -> Option<u32>,
    ) -> Option<(u32, u32)> {
        let threads = match self.threads {
            Some(threads) => threads,
            None => physical_cores()
                .filter(|cores| *cores > 0)
                .or(self.threads_batch)?,
        };
        Some((threads, self.threads_batch.unwrap_or(threads)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{Config, parse_config};
    use crate::launch::LaunchRequest;
    use crate::launcher::build_command;
    use crate::testkit::TempDir;
    use crate::units::Port;
    use std::fs;

    const CATALOG: &str = include_str!("../../tests/fixtures/catalog.toml");

    /// The fixture catalog loaded from a directory, with `overlay` as the local overlay beside it.
    fn load(overlay: Option<&str>) -> Config {
        let temp = TempDir::new("host-settings");
        let catalog = temp.join("inference-brain.models.toml");
        fs::write(&catalog, CATALOG).unwrap();
        if let Some(text) = overlay {
            fs::write(temp.join("inference-brain.local.toml"), text).unwrap();
        }
        Config::load_with_env(&catalog, |_| None).unwrap()
    }

    fn freetoken_args(config: &Config) -> Vec<String> {
        let request = LaunchRequest {
            model: "freetoken-test".into(),
            preset: "balanced".into(),
            port: Some(Port::from(18087)),
            extra_args: Vec::new(),
        };
        build_command(config, &request).unwrap().args
    }

    /// The model directory the fixture catalog names, so that an overlay can state it again.
    const MODEL_DIR: &str = "/tmp/inference-test-models";

    #[test]
    fn an_overlay_without_settings_gpu_changes_nothing() {
        let plain = load(None);
        let paths_only = load(Some(&format!("[settings]\nmodel_dir = \"{MODEL_DIR}\"\n")));
        let empty = load(Some(""));
        for config in [&plain, &paths_only, &empty] {
            assert_eq!(config.host, HostSettings::default());
            assert_eq!(config.host.gpu, None);
            // Nothing of the command moves, byte for byte.
            assert_eq!(freetoken_args(config), freetoken_args(&plain));
            assert!(!freetoken_args(config).iter().any(|arg| arg == "--gpu"));
        }
        // With the key the only difference is the pair the adapter adds.
        let hosted = load(Some(&format!(
            "[settings]\nmodel_dir = \"{MODEL_DIR}\"\ngpu = 1\n"
        )));
        let mut args = freetoken_args(&hosted);
        let at = args.iter().position(|arg| arg == "--gpu").unwrap();
        assert_eq!(args[at + 1], "1");
        args.drain(at..at + 2);
        assert_eq!(args, freetoken_args(&plain));
    }

    #[test]
    fn the_overlay_names_the_gpu_and_the_catalog_cannot() {
        let config = load(Some("[settings]\ngpu = 1\n"));
        assert_eq!(config.host.gpu, Some(1));
        assert_eq!(load(Some("[settings]\ngpu = 0\n")).host.gpu, Some(0));

        // A machine fact: the committed catalog refuses it like any unknown key.
        let in_catalog = CATALOG.replacen("[settings]\n", "[settings]\ngpu = 1\n", 1);
        assert!(parse_config(&in_catalog).is_err());
    }

    fn panics() -> Option<u32> {
        panic!("the physical cores were asked for although the settings answer");
    }

    #[test]
    fn configured_threads_win_and_the_batch_follows_them_by_default() {
        let set = |threads, threads_batch| HostSettings {
            threads,
            threads_batch,
            ..HostSettings::default()
        };
        assert_eq!(set(Some(8), None).thread_defaults(panics), Some((8, 8)));
        assert_eq!(set(Some(8), Some(4)).thread_defaults(panics), Some((8, 4)));
        // The batch alone: the threads come from the cores, or from the batch when the host
        // does not say.
        assert_eq!(set(None, Some(6)).thread_defaults(|| Some(8)), Some((8, 6)));
        assert_eq!(set(None, Some(6)).thread_defaults(|| None), Some((6, 6)));
    }

    #[test]
    fn without_a_setting_the_physical_cores_are_the_default_and_no_answer_is_none() {
        let host = HostSettings::default();
        assert_eq!(host.thread_defaults(|| Some(8)), Some((8, 8)));
        assert_eq!(host.thread_defaults(|| Some(1)), Some((1, 1)));
        assert_eq!(host.thread_defaults(|| None), None);
    }

    #[test]
    fn the_overlay_names_the_threads_and_the_catalog_cannot() {
        let config = load(Some("[settings]\nthreads = 8\nthreads_batch = 6\n"));
        assert_eq!(
            (config.host.threads, config.host.threads_batch),
            (Some(8), Some(6))
        );
        let only_threads = load(Some("[settings]\nthreads = 12\n"));
        assert_eq!(
            (only_threads.host.threads, only_threads.host.threads_batch),
            (Some(12), None)
        );
        assert_eq!(load(None).host.threads, None);

        // A machine fact: the committed catalog refuses both like any unknown key.
        for key in ["threads", "threads_batch"] {
            let in_catalog =
                CATALOG.replacen("[settings]\n", &format!("[settings]\n{key} = 8\n"), 1);
            assert!(parse_config(&in_catalog).is_err(), "{key}");
        }
    }

    #[test]
    fn threads_that_are_no_count_are_refused_by_the_overlay() {
        for key in ["threads", "threads_batch"] {
            for value in ["0", "-1", "\"8\"", "1.5", "[8]"] {
                let temp = TempDir::new("host-settings-bad-threads");
                let catalog = temp.join("inference-brain.models.toml");
                fs::write(&catalog, CATALOG).unwrap();
                fs::write(
                    temp.join("inference-brain.local.toml"),
                    format!("[settings]\n{key} = {value}\n"),
                )
                .unwrap();
                let error = Config::load_with_env(&catalog, |_| None).unwrap_err();
                assert!(
                    error.to_string().contains("local config"),
                    "{key} = {value}: {error}"
                );
            }
        }
    }

    #[test]
    fn a_gpu_that_is_no_index_is_refused_by_the_overlay() {
        for value in ["-1", "\"0\"", "1.5", "[0]"] {
            let temp = TempDir::new("host-settings-bad");
            let catalog = temp.join("inference-brain.models.toml");
            fs::write(&catalog, CATALOG).unwrap();
            fs::write(
                temp.join("inference-brain.local.toml"),
                format!("[settings]\ngpu = {value}\n"),
            )
            .unwrap();
            let error = Config::load_with_env(&catalog, |_| None).unwrap_err();
            assert!(
                error.to_string().contains("local config"),
                "{value}: {error}"
            );
        }
    }
}
