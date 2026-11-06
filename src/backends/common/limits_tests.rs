//! A family's process-group escapes belong to its abbreviating match, and the port a request
//! launches on is decided in one place.
use super::*;

const POLICY: ArgPolicy = ArgPolicy {
    family: "Toy",
    reserved: &["--port"],
    reserved_match: ReservedMatch::Abbreviated {
        process_group_escapes: &["--shell-mode"],
    },
    llama_only: &[],
};

fn args(list: &[&str]) -> Vec<String> {
    list.iter().map(ToString::to_string).collect()
}

fn escapes(policy: &ArgPolicy) -> &'static [&'static str] {
    match policy.reserved_match {
        ReservedMatch::Abbreviated {
            process_group_escapes,
        } => process_group_escapes,
        ReservedMatch::Exact => &[],
    }
}

#[test]
fn an_abbreviating_family_refuses_a_process_group_escape_and_its_prefixes() {
    for argument in ["--shell-mode", "--shell-mode=on", "--shell"] {
        let error = reject_reserved_abbreviated(
            &POLICY,
            escapes(&POLICY),
            ArgSource::Request,
            &args(&[argument]),
        )
        .unwrap_err();
        assert!(
            matches!(error, LaunchError::ProcessGroupEscape { ref option, .. } if option == "--shell-mode"),
            "{argument}: {error:?}"
        );
    }
}

#[test]
fn the_escape_check_comes_before_the_reserved_check_for_the_same_argument() {
    let policy = ArgPolicy {
        reserved: &["--shell-mode"],
        ..POLICY
    };
    let error = reject_reserved_abbreviated(
        &policy,
        escapes(&policy),
        ArgSource::Model,
        &args(&["--shell-mode"]),
    )
    .unwrap_err();
    assert!(
        matches!(error, LaunchError::ProcessGroupEscape { .. }),
        "{error:?}"
    );
}

#[test]
fn an_exact_family_has_no_escapes_to_check_and_matches_only_whole_options() {
    let exact = ArgPolicy {
        reserved_match: ReservedMatch::Exact,
        ..POLICY
    };
    assert!(escapes(&exact).is_empty());
    // An abbreviation is another option to an exact family; `--shell-mode` is no reserved one.
    for argument in ["--po", "--shell-mode", "--port-x"] {
        assert!(
            reject_reserved_exact(&exact, ArgSource::Request, &args(&[argument])).is_ok(),
            "{argument}"
        );
    }
    for argument in ["--port", "--port=1"] {
        let error =
            reject_reserved_exact(&exact, ArgSource::Request, &args(&[argument])).unwrap_err();
        assert!(
            matches!(error, LaunchError::ReservedOption { .. }),
            "{argument}"
        );
    }
}

#[test]
fn the_requested_port_is_the_requests_own_else_the_catalogs_default() {
    let config =
        crate::config::parse_config(include_str!("../../../tests/fixtures/catalog.toml")).unwrap();
    let mut request = LaunchRequest {
        model: "any".into(),
        preset: "balanced".into(),
        port: None,
        extra_args: Vec::new(),
    };
    assert_eq!(
        requested_port(&config, &request),
        config.settings.default_port
    );
    request.port = Some(Port::from(12_345));
    assert_eq!(requested_port(&config, &request), Port::from(12_345));
    request.port = Some(Port::from(0));
    assert_eq!(
        requested_port(&config, &request),
        Port::from(0),
        "refusing port 0 is each family's own check"
    );
}
