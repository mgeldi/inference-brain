//! Whether a catalog row that is on this PC still cannot start as it is set up: the judgment the
//! public port's list is filtered by (`views::routing_view`), N4 of build A's acceptance.
//!
//! A row whose model and engine are both here can still be refused by its first start: the
//! adapter refuses its arguments (a Strata row of an older build without its pack), or a file its
//! arguments name is missing (an Edge0 folder without one of its members, an mmproj that is gone).
//! Such a row is no model a client can be served by. The judgment reads the default launch's plan
//! the model list resolves anyway and the artifact check a start makes (stat-level); the engine's
//! own completeness check (`launcher::inspect`) runs a program and is left to the start. A row
//! that misses its model or its engine, or is archived, is its availability's question and is not
//! judged here. Start at [`start_refused`].

use crate::launch::LaunchError;
use crate::launch::plan::LaunchPlan;
use crate::protocol::models::Availability;

/// Whether the row of `availability`, whose default launch resolved to `plan`, cannot start as it
/// is set up: it is all here (`Available`) and the plan is refused, or names a file that is not
/// there.
pub(super) fn start_refused(
    availability: Availability,
    plan: &Result<LaunchPlan, LaunchError>,
) -> bool {
    availability == Availability::Available
        && plan.as_ref().map_or(true, |plan| {
            let command = plan.command();
            let capabilities = command.backend.capabilities();
            (capabilities.artifact_arguments)
                .validate(
                    &command.args,
                    capabilities.artifact_policy,
                    &command.model_key,
                )
                .is_err()
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backends::builds::EngineBuilds;
    use crate::config::{Config, parse_config};
    use crate::launch::LaunchRequest;
    use crate::launch::plan::LaunchRole;
    use crate::testkit::TempDir;

    const KEY: &str = "llama-test";

    fn catalog(temp: &TempDir) -> Config {
        let mut config = parse_config(include_str!("../../tests/fixtures/catalog.toml")).unwrap();
        config.settings.model_dir = temp.join("models");
        std::fs::create_dir_all(&config.settings.model_dir).unwrap();
        std::fs::write(config.settings.model_dir.join("test.gguf"), b"GGUF").unwrap();
        config
    }

    fn plan(config: &Config) -> Result<LaunchPlan, LaunchError> {
        let request = LaunchRequest {
            model: KEY.to_owned(),
            preset: config.settings.default_preset.clone(),
            port: None,
            extra_args: Vec::new(),
        };
        let builds = EngineBuilds::static_only();
        LaunchPlan::resolve(config, &builds, &request, LaunchRole::Preview)
    }

    #[test]
    fn a_row_that_is_here_and_names_a_missing_file_cannot_start() {
        let temp = TempDir::new("start-refused");
        let mut config = catalog(&temp);
        let whole = plan(&config);
        assert!(whole.is_ok(), "{whole:?}");
        assert!(!start_refused(Availability::Available, &whole));

        let missing = temp.join("models").join("missing-mmproj.gguf");
        let model = config.models.iter_mut().find(|m| m.key == KEY).unwrap();
        model
            .args
            .extend(["--mmproj".to_owned(), missing.display().to_string()]);
        let broken = plan(&config);
        assert!(start_refused(Availability::Available, &broken));
        // A row whose model or engine is not here is its availability's question.
        assert!(!start_refused(Availability::Missing, &broken));
        assert!(!start_refused(Availability::BackendMissing, &broken));
    }

    #[test]
    fn a_row_whose_arguments_the_adapter_refuses_cannot_start() {
        let refused = Err(LaunchError::PleWithoutEmbedding);
        assert!(start_refused(Availability::Available, &refused));
        assert!(!start_refused(Availability::Archived, &refused));
    }
}
