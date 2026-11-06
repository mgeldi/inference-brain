//! `[settings].gateway_max_body_mib`, `[settings].gateway_switch_dwell_secs` and
//! `[settings].gateway_switch_deadline_secs`: the largest request body the public inference port
//! reads, the dwell a routed switch honours before it switches a freshly ready model away, and
//! the deadline of the switch's one host call.
use super::*;

fn catalog(setting: &str) -> String {
    format!(
        r#"
[settings]
default_model = "minimal"
default_preset = "balanced"
default_port = 8081
llama_cpp_dir = "/tmp/llama.cpp"
model_dir = "/tmp/models"
{setting}

[[models]]
key = "minimal"
file = "minimal.gguf"
alias = "minimal"
purpose = "test"
context = 4096
quant = "Q4"
kv = "K=q8_0,V=q8_0"
backend = "raw llama.cpp"
hint = "test"
args = []
"#
    )
}

#[test]
fn a_catalog_that_says_nothing_gets_the_default_body_limit() {
    let config = parse_config(&catalog("")).unwrap();

    assert_eq!(
        config.settings.gateway_max_body_mib,
        DEFAULT_GATEWAY_MAX_BODY_MIB
    );
    assert_eq!(DEFAULT_GATEWAY_MAX_BODY_MIB, 64);
}

#[test]
fn the_body_limit_is_what_the_catalog_says() {
    let config = parse_config(&catalog("gateway_max_body_mib = 8")).unwrap();

    assert_eq!(config.settings.gateway_max_body_mib, 8);
}

#[test]
fn a_body_limit_of_zero_is_refused() {
    let error = parse_config(&catalog("gateway_max_body_mib = 0")).unwrap_err();

    assert!(
        matches!(error, ConfigError::SettingsGatewayBodyLimit),
        "{error:?}"
    );
}

#[test]
fn a_body_limit_that_is_not_a_whole_number_of_mib_is_refused() {
    for value in ["-1", "1.5", "\"big\""] {
        assert!(
            parse_config(&catalog(&format!("gateway_max_body_mib = {value}"))).is_err(),
            "{value}"
        );
    }
}

#[test]
fn a_catalog_that_says_nothing_gets_the_default_switch_dwell() {
    let config = parse_config(&catalog("")).unwrap();

    assert_eq!(
        config.settings.gateway_switch_dwell_secs,
        DEFAULT_GATEWAY_SWITCH_DWELL_SECS
    );
    assert_eq!(DEFAULT_GATEWAY_SWITCH_DWELL_SECS, 30);
}

#[test]
fn the_switch_dwell_is_what_the_catalog_says_and_zero_means_no_dwell() {
    let config = parse_config(&catalog("gateway_switch_dwell_secs = 7")).unwrap();
    assert_eq!(config.settings.gateway_switch_dwell_secs, 7);

    let off = parse_config(&catalog("gateway_switch_dwell_secs = 0")).unwrap();
    assert_eq!(
        off.settings.gateway_switch_dwell_secs, 0,
        "zero is no dwell, not a refusal"
    );
}

/// R-M3-50: `[settings].gateway_switch_deadline_secs` — how long the routed switch's **host
/// call** may stand. The default is ten minutes: a real switch stops one launch and starts
/// another on the same card.
#[test]
fn a_catalog_that_says_nothing_gets_the_default_switch_deadline() {
    let config = parse_config(&catalog("")).unwrap();

    assert_eq!(
        config.settings.gateway_switch_deadline_secs,
        DEFAULT_GATEWAY_SWITCH_DEADLINE_SECS
    );
    assert_eq!(DEFAULT_GATEWAY_SWITCH_DEADLINE_SECS, 600);
}

#[test]
fn the_switch_deadline_is_what_the_catalog_says() {
    let config = parse_config(&catalog("gateway_switch_deadline_secs = 45")).unwrap();

    assert_eq!(config.settings.gateway_switch_deadline_secs, 45);
}

/// A deadline of `0` is a switch whose host call must never be waited on at all: every routed
/// request would be refused the moment the step started, while the step runs. Unlike the dwell
/// (`0` means no dwell) and the rate limit (`0` means no limit), there is no reading of a
/// zero-second deadline that means "unbounded".
#[test]
fn a_switch_deadline_of_zero_is_refused() {
    let error = parse_config(&catalog("gateway_switch_deadline_secs = 0")).unwrap_err();

    assert!(
        matches!(error, ConfigError::SettingsGatewaySwitchDeadline),
        "{error:?}"
    );
    assert!(
        error
            .to_string()
            .contains("gateway_switch_deadline_secs must be greater than zero"),
        "{error}"
    );
}

#[test]
fn a_switch_deadline_that_is_not_a_whole_number_of_seconds_is_refused() {
    for value in ["-1", "1.5", "\"a minute\""] {
        assert!(
            parse_config(&catalog(&format!("gateway_switch_deadline_secs = {value}"))).is_err(),
            "{value}"
        );
    }
}

/// T-043: `[settings].gateway_auth` — `token` (the default) demands the bearer token on every
/// route of the public port; `off` is honoured for a loopback bind only.
#[test]
fn a_catalog_that_says_nothing_demands_the_token() {
    let config = parse_config(&catalog("")).unwrap();

    assert_eq!(config.settings.gateway_auth, GatewayAuth::Token);
    assert_eq!(GatewayAuth::default(), GatewayAuth::Token);
    assert_eq!(GatewayAuth::Token.to_string(), "token");
}

#[test]
fn the_auth_word_is_the_catalogs_and_an_unknown_word_is_refused() {
    let off = parse_config(&catalog("gateway_auth = \"off\"")).unwrap();
    assert_eq!(off.settings.gateway_auth, GatewayAuth::Off);
    assert_eq!(off.settings.gateway_auth.to_string(), "off");

    for word in ["never", "Token", ""] {
        let error = parse_config(&catalog(&format!("gateway_auth = \"{word}\""))).unwrap_err();
        assert!(
            matches!(error, ConfigError::SettingsGatewayAuth { .. }),
            "{word}: {error}"
        );
        assert!(error.to_string().contains("gateway_auth"), "{error}");
    }
}

/// T-043: `[settings].gateway_allowed_hosts` — the names a `Host` may carry beside the bound
/// host and the loopback names. The default is no extra names.
#[test]
fn the_allowed_hosts_default_to_nothing_and_read_the_list() {
    let config = parse_config(&catalog("")).unwrap();
    assert!(config.settings.gateway_allowed_hosts.is_empty());

    let listed = parse_config(&catalog(
        "gateway_allowed_hosts = [\"gw.example\", \"brain.local\"]",
    ))
    .unwrap();
    assert_eq!(
        listed.settings.gateway_allowed_hosts,
        ["gw.example", "brain.local"]
    );

    let empty = parse_config(&catalog("gateway_allowed_hosts = [\"\"]"));
    assert!(
        matches!(empty, Err(ConfigError::SettingsGatewayAllowedHosts)),
        "an empty name is a typo, not a rule: {empty:?}"
    );
    // M-5: a name of spaces is the same typo. `host_name` trims, so it would be the empty name,
    // and the empty name is what a `Host` of `:80` and an empty `Origin` authority carry.
    for blank in [
        "[\" \"]",
        "[\"  \", \"gw.example\"]",
        "[\"\", \"gw.example\"]",
    ] {
        let spaced = parse_config(&catalog(&format!("gateway_allowed_hosts = {blank}")));
        assert!(
            matches!(spaced, Err(ConfigError::SettingsGatewayAllowedHosts)),
            "{blank} is no name: {spaced:?}"
        );
    }
    assert!(
        parse_config(&catalog("gateway_allowed_hosts = [\" gw.example \"]")).is_ok(),
        "a name with spaces around it is the name, trimmed by the rule that reads it"
    );
}

/// R-M3-38: `[settings].gateway_switch_max_per_minute` — the routed switches one gateway may
/// start in a minute; `0` is no limit. The default is six.
#[test]
fn the_switch_rate_limit_defaults_to_six_and_zero_is_no_limit() {
    let config = parse_config(&catalog("")).unwrap();
    assert_eq!(
        config.settings.gateway_switch_max_per_minute,
        DEFAULT_GATEWAY_SWITCH_MAX_PER_MINUTE
    );
    assert_eq!(DEFAULT_GATEWAY_SWITCH_MAX_PER_MINUTE, 6);

    let raised = parse_config(&catalog("gateway_switch_max_per_minute = 20")).unwrap();
    assert_eq!(raised.settings.gateway_switch_max_per_minute, 20);

    let none = parse_config(&catalog("gateway_switch_max_per_minute = 0")).unwrap();
    assert_eq!(
        none.settings.gateway_switch_max_per_minute, 0,
        "zero is no limit, not a refusal"
    );

    for value in ["-1", "1.5", "\"six\""] {
        assert!(
            parse_config(&catalog(&format!(
                "gateway_switch_max_per_minute = {value}"
            )))
            .is_err(),
            "{value}"
        );
    }
}
