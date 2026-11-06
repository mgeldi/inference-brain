//! The wire of the energy ledger: the query string, the words, and the shapes of the documents.

use super::energy::*;
use serde_json::json;

#[test]
fn a_history_query_is_parsed_once_from_its_three_keys() {
    let query = HistoryQuery::parse("from_ms=1761951600000&to_ms=1762038000000&step=1h").unwrap();
    assert_eq!(
        query,
        HistoryQuery {
            from_ms: 1_761_951_600_000,
            to_ms: 1_762_038_000_000,
            step: Step::Hour,
        }
    );
    // Order does not matter, unknown keys are ignored, the first of a repeated key wins.
    let other = HistoryQuery::parse("step=1mo&junk=1&to_ms=9&from_ms=1&to_ms=5").unwrap();
    assert_eq!(
        (other.from_ms, other.to_ms, other.step),
        (1, 9, Step::Month)
    );
}

#[test]
fn a_query_that_is_wrong_says_how() {
    let refusal = |query: &str| HistoryQuery::parse(query).unwrap_err();
    assert_eq!(
        refusal("to_ms=2&step=1h"),
        QueryError::MissingKey("from_ms")
    );
    assert_eq!(
        refusal("from_ms=1&step=1h"),
        QueryError::MissingKey("to_ms")
    );
    assert_eq!(refusal("from_ms=1&to_ms=2"), QueryError::MissingKey("step"));
    assert_eq!(refusal(""), QueryError::MissingKey("from_ms"));
    assert_eq!(
        refusal("from_ms=x&to_ms=2&step=1h"),
        QueryError::BadNumber { key: "from_ms" }
    );
    assert_eq!(
        refusal("from_ms=1&to_ms=-2&step=1h"),
        QueryError::BadNumber { key: "to_ms" }
    );
    assert_eq!(
        refusal("from_ms=1&to_ms=253402300799001&step=1h"),
        QueryError::BadNumber { key: "to_ms" }
    );
    assert_eq!(
        refusal("from_ms=1&to_ms=2&step=2h"),
        QueryError::BadStep { value: "2h".into() }
    );
    assert_eq!(refusal("from_ms=2&to_ms=2&step=1h"), QueryError::EmptyRange);
    assert_eq!(refusal("from_ms=3&to_ms=2&step=1h"), QueryError::EmptyRange);
    assert_eq!(
        refusal("from_ms=1&to_ms=2&step=2h").to_string(),
        "`2h` is not a step; use 10s, 1m, 5m, 1h, 1d or 1mo"
    );
}

/// `path` is the inverse of `parse`: the query a client asks for is what the daemon reads.
#[test]
fn a_query_path_is_what_parse_reads_back() {
    for (from_ms, to_ms, step) in [
        (1_761_951_600_000, 1_762_038_000_000, Step::Hour),
        (86_400_000, 172_800_000, Step::Day),
        (1, 253_402_300_799_000, Step::TenSeconds),
    ] {
        let query = HistoryQuery {
            from_ms,
            to_ms,
            step,
        };
        let path = query.path();
        assert!(path.starts_with("/energy/history?"));
        assert_eq!(
            HistoryQuery::parse(&path["/energy/history?".len()..]).unwrap(),
            query
        );
    }
}

/// The tariff bodies the price rows post are what the daemon reads back.
#[test]
fn the_tariff_bodies_are_what_the_daemon_reads_back() {
    let bodies = [
        serde_json::to_string(&TariffRequest {
            per_kwh: Some(0.3285),
            currency: Some("CHF".into()),
            applies: AppliesWord::FromNow,
            ..TariffRequest::default()
        })
        .unwrap(),
        serde_json::to_string(&TariffRequest {
            clear: true,
            ..TariffRequest::default()
        })
        .unwrap(),
        serde_json::to_string(&TariffRequest {
            per_kwh: Some(0.32),
            currency: Some("EUR".into()),
            applies: AppliesWord::WholeHistory,
            if_absent: true,
            ..TariffRequest::default()
        })
        .unwrap(),
    ];
    for body in &bodies {
        let back: TariffRequest = serde_json::from_str(body).unwrap();
        assert_eq!(
            serde_json::to_string(&back).unwrap(),
            *body,
            "the daemon's parse of the body is the body"
        );
    }
}

#[test]
fn the_step_words_are_the_wire_words_both_ways() {
    for (step, word) in [
        (Step::TenSeconds, "10s"),
        (Step::Minute, "1m"),
        (Step::FiveMinutes, "5m"),
        (Step::Hour, "1h"),
        (Step::Day, "1d"),
        (Step::Month, "1mo"),
    ] {
        assert_eq!(step.as_str(), word);
        assert_eq!(step.to_string(), word);
        assert_eq!(Step::from_word(word), Some(step));
        assert_eq!(serde_json::to_value(step).unwrap(), json!(word));
        assert_eq!(serde_json::from_value::<Step>(json!(word)).unwrap(), step);
    }
    assert_eq!(Step::from_word("1M"), None);
    assert_eq!(Step::Hour.fixed_seconds(), None);
    assert_eq!(Step::FiveMinutes.fixed_seconds(), Some(300));
}

#[test]
fn the_sources_serialize_as_words_and_null() {
    let sources = SourcesDto {
        cpu: Some(CpuSourceKind::Rapl),
        gpu: None,
    };
    assert_eq!(
        serde_json::to_value(sources).unwrap(),
        json!({"cpu": "rapl", "gpu": null})
    );
    assert_eq!(
        CpuSourceKind::from_word("hwmon"),
        Some(CpuSourceKind::Hwmon)
    );
    assert_eq!(CpuSourceKind::from_word("acpi"), None);
    assert_eq!(
        serde_json::to_value(GpuSource::Power).unwrap(),
        json!("power")
    );
}

#[test]
fn a_figure_that_is_not_known_is_null_and_never_zero() {
    let figures = FiguresDto::default();
    let value = serde_json::to_value(&figures).unwrap();
    for key in [
        "cpu_wh",
        "gpu_wh",
        "total_wh",
        "cpu_cost",
        "gpu_cost",
        "total_cost",
        "cpu_mean_w",
        "gpu_mean_w",
        "total_mean_w",
        "cpu_peak_w",
        "gpu_peak_w",
        "total_peak_w",
    ] {
        assert_eq!(value[key], json!(null), "{key}");
    }
    for key in ["recorded_s", "cpu_s", "gpu_s"] {
        assert_eq!(value[key], json!(0), "{key}");
    }
}

#[test]
fn a_bucket_and_the_totals_share_the_figures_and_differ_in_their_own_keys() {
    let bucket = serde_json::to_value(BucketDto {
        start_ms: 1,
        end_ms: 2,
        figures: FiguresDto::default(),
    })
    .unwrap();
    let totals = serde_json::to_value(TotalsDto {
        figures: FiguresDto::default(),
        span_s: 7,
    })
    .unwrap();
    assert_eq!(
        (bucket["start_ms"].clone(), bucket["end_ms"].clone()),
        (json!(1), json!(2))
    );
    assert_eq!(bucket.get("span_s"), None);
    assert_eq!(totals["span_s"], json!(7));
    assert_eq!(totals.get("start_ms"), None);
    assert_eq!(bucket["cpu_wh"], totals["cpu_wh"]);
    let back: TotalsDto = serde_json::from_value(totals).unwrap();
    assert_eq!(back.span_s, 7);
}

#[test]
fn the_tariff_documents_read_back_what_they_wrote() {
    let tariff = TariffDto {
        currency: Some("EUR".into()),
        steps: vec![PriceStepDto {
            from_ms: 0,
            per_kwh: 0.32,
        }],
        current: Some(CurrentPriceDto {
            per_kwh: 0.32,
            since_ms: 0,
        }),
        revision: 3,
    };
    let value = serde_json::to_value(&tariff).unwrap();
    assert_eq!(
        value,
        json!({"currency":"EUR","steps":[{"from_ms":0,"per_kwh":0.32}],"current":{"per_kwh":0.32,"since_ms":0},"revision":3})
    );
    let applied = serde_json::to_value(TariffAppliedDto {
        tariff: tariff.clone(),
        applied: true,
    })
    .unwrap();
    assert_eq!(applied["applied"], json!(true));
    assert_eq!(applied["revision"], json!(3));
    assert_eq!(serde_json::from_value::<TariffDto>(value).unwrap(), tariff);
    assert_eq!(
        serde_json::to_value(TariffDto::default()).unwrap(),
        json!({"currency":null,"steps":[],"current":null,"revision":0})
    );
}

#[test]
fn the_dashboard_component_defaults_to_a_ledger_that_keeps_nothing() {
    assert_eq!(
        serde_json::to_value(EnergyDto::default()).unwrap(),
        json!({
            "tariff": null,
            "sources": {"cpu": null, "gpu": null},
            "persistence": {"status": "memory_only", "error": null},
            "recorded_since_ms": null
        })
    );
    for (status, word) in [
        (PersistenceStatus::Writable, "writable"),
        (PersistenceStatus::MemoryOnly, "memory_only"),
        (PersistenceStatus::Locked, "locked"),
        (PersistenceStatus::Failed, "failed"),
    ] {
        assert_eq!(serde_json::to_value(status).unwrap(), json!(word));
    }
}

#[test]
fn a_rate_leaves_out_what_it_does_not_have() {
    let rate = ElectricityRateDto {
        basis: RateBasis::Gpu,
        wh_per_million_output: 2_412.5,
        cost_per_million_output: None,
        currency: None,
        measured_pct: None,
        approximate: false,
        requests: 41,
        output_tokens: 182_340,
        few: false,
    };
    assert_eq!(
        serde_json::to_value(&rate).unwrap(),
        json!({"basis":"gpu","wh_per_million_output":2412.5,"approximate":false,"requests":41,"output_tokens":182340,"few":false})
    );
    let priced = ElectricityRateDto {
        basis: RateBasis::CpuAndGpu,
        cost_per_million_output: Some(0.772),
        currency: Some("EUR".into()),
        measured_pct: Some(62),
        ..rate
    };
    let value = serde_json::to_value(&priced).unwrap();
    assert_eq!(value["basis"], json!("cpu_and_gpu"));
    assert_eq!(value["measured_pct"], json!(62));
    assert_eq!(
        serde_json::from_value::<ElectricityRateDto>(value).unwrap(),
        priced
    );
}

#[test]
fn the_cost_since_load_leaves_out_the_cpu_it_does_not_know() {
    let cost = EnergyCostDto {
        total: 0.09,
        gpu: 0.09,
        cpu: None,
        currency: "EUR".into(),
        basis: RateBasis::Gpu,
    };
    assert_eq!(
        serde_json::to_value(cost).unwrap(),
        json!({"total":0.09,"gpu":0.09,"currency":"EUR","basis":"gpu"})
    );
}
