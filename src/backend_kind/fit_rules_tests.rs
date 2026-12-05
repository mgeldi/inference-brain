//! The fit rules the engines declare, and the cache types the table of one engine names.
//!
//! Rule 12 says a difference between backends is data, so the check here is that **every** kind
//! declares a rule and that the rule names the flags of its own engine. The second half is the
//! table a rule depends on: Strata's `--kv` takes words, and the memory estimate sizes a cache of
//! one of them only if the engine's `kv_types` table names it. A word the row's knob accepts and
//! the table leaves out would make every launch that states it `unknown`.

use super::BackendKind;
use super::fit_rules::KnobField;
use super::fit_rules::{ExpertCache, ExpertsRule, FitRule, PleIo};
use super::knobs::{Knob, ValueRule};

#[test]
fn every_kind_declares_the_rule_that_judges_its_rows() {
    // Each kind names its rule, and no two engines that place their launches differently share
    // one by accident.
    let declared = |kind: BackendKind| match kind.capabilities().fit {
        FitRule::Resident => "resident",
        FitRule::Pack(_) => "pack",
        FitRule::Share(_) => "share",
        FitRule::Stream(_) => "stream",
        FitRule::Folder(_) => "folder",
    };
    for (kind, rule) in [
        (BackendKind::LlamaCpp, "resident"),
        (BackendKind::NInfer, "resident"),
        (BackendKind::Strata, "pack"),
        (BackendKind::PolyStrata, "pack"),
        (BackendKind::Vllm, "share"),
        (BackendKind::FreeToken, "stream"),
        (BackendKind::Edge0, "folder"),
        (BackendKind::Basalt, "pack"),
    ] {
        assert_eq!(declared(kind), rule, "{kind:?}");
    }
    assert_eq!(
        BackendKind::ALL.len(),
        8,
        "a new kind needs its rule in the table above, and the tests of the rules"
    );
}

#[test]
fn every_flag_a_pack_rule_names_is_a_knob_row_of_its_own_engine() {
    // A renamed option moves the rule with it. The rule data is checked against the engine's own
    // knob rows; the cases the rules stand for (the arena, the mapped modes, the table) are
    // asserted by their behaviour in `launcher::fit::pack_tests`, from the engine's help.
    for kind in [
        BackendKind::Strata,
        BackendKind::PolyStrata,
        BackendKind::Basalt,
    ] {
        let pack = kind.capabilities().fit.as_pack().expect("a Pack rule");
        let fields = kind.spec().knobs;
        let names = |field: KnobField| {
            fields
                .iter()
                .any(|decl| (decl.knob, decl.field) == (field.knob, field.field))
        };
        let opt_out = match pack.experts {
            ExpertsRule::Arena { opt_out } => opt_out.iter().map(|flag| flag.field).collect(),
            ExpertsRule::FileCache => Vec::new(),
        };
        for field in std::iter::once(pack.reserve)
            .chain(pack.expert_cache)
            .chain(pack.kv_resident)
            .chain(pack.ple_io)
            .chain(pack.draft_head.map(|head| head.option))
            .chain(pack.unplaced.iter().copied())
            .chain(opt_out)
        {
            assert!(names(field), "{kind:?}: {} is a knob row", field.field);
        }
    }
}

/// Basalt splits its model over the card and the RAM with the engine's own words: the experts go
/// through the file cache, which falls back to a file mapping when RAM is short
/// (`docs/configuration/index.md`: "`resident-experts` … Falls back to a file mapping when RAM is
/// short"), so there is no arena to leave and no hard gate on the launch. The reserve it leaves is
/// the engine's own default, and no weight of a row stands outside the one pack file.
#[test]
fn basalt_places_its_experts_through_the_file_cache_and_leaves_the_engine_default() {
    let basalt = BackendKind::Basalt
        .capabilities()
        .fit
        .as_pack()
        .expect("Pack");
    assert_eq!(basalt.experts, ExpertsRule::FileCache);
    assert_eq!(basalt.unplaced, []);
    assert_eq!(
        (basalt.ple_io, basalt.draft_head),
        (None, None),
        "the pack file carries the drafter and there is no embedding table to place"
    );
    assert_eq!(
        basalt.default_reserve_mib,
        Some(700),
        "`vram-reserve-mib` … 700: the engine sizes its own cache from what the card has left"
    );
    assert_eq!(
        basalt.expert_cache.map(|field| field.field),
        Some("expert_cache"),
        "`--expert-cache auto|N` is the word that sizes the cache on the card"
    );
}

#[test]
fn strata_leaves_its_arena_by_two_flags_and_polystrata_has_none() {
    // `strata --help`: the arena is the default and `--mmap-experts` and `--resident-experts` are
    // the two ways out of it. PolyStrata reads the experts the card's cache misses through the
    // file cache and has no flag for it, no expert-cache flag, no resident window, no
    // `--ple-io`, no draft directory; a draft model of its own is an `unplaced` weight.
    let strata = BackendKind::Strata
        .capabilities()
        .fit
        .as_pack()
        .expect("Pack");
    let poly = BackendKind::PolyStrata
        .capabilities()
        .fit
        .as_pack()
        .expect("Pack");
    let ExpertsRule::Arena { opt_out } = strata.experts else {
        panic!("Strata's experts are the arena unless the row opts out");
    };
    let mut words: Vec<_> = opt_out.iter().map(|flag| flag.field.field).collect();
    words.sort_unstable();
    assert_eq!(words, ["mmap_experts", "resident_experts"]);
    assert_eq!(poly.experts, ExpertsRule::FileCache);
    assert_eq!(
        (
            poly.expert_cache,
            poly.kv_resident,
            poly.ple_io,
            poly.draft_head
        ),
        (None, None, None, None)
    );
    assert_eq!(
        poly.unplaced
            .iter()
            .map(|field| field.field)
            .collect::<Vec<_>>(),
        ["draft_model"]
    );
    assert_eq!(
        strata.reserve, poly.reserve,
        "both engines spell the reserve the same way"
    );
    // A ready-made pack's tables, and the MTP directory's two weight files.
    assert_eq!(
        strata
            .unplaced
            .iter()
            .map(|field| field.field)
            .collect::<Vec<_>>(),
        ["ple_file", "embd_file"]
    );
    assert_eq!(
        strata.draft_head.map(|head| head.files),
        Some(&["dense.bin", "experts.bin"][..])
    );
}

#[test]
fn stratas_kv_table_names_the_word_its_knob_accepts() {
    // The adapter lets a row state `int8` for `--kv` (`ValueRule::OneOf`), and the estimate sizes
    // a cache of that word only from the engine's table. `fp16` is the engine's word for a
    // full-precision cache and the adapter does not accept it; it is declared with its cost so a
    // row that names no type — which caches at f16 — cannot be read as an unknown cache.
    let table = BackendKind::Strata.spec().kv_types;
    let accepted = BackendKind::Strata
        .spec()
        .knobs
        .iter()
        .find(|decl| (decl.knob, decl.field) == (Knob::Kv, "dtype"))
        .expect("Strata's --kv row");
    let words = match accepted.value {
        ValueRule::OneOf(words) => words,
        rule => panic!("Strata's --kv takes words, not {rule:?}"),
    };
    for word in words {
        assert!(
            table.iter().any(|row| row.name == *word),
            "the table names the word the knob accepts: {word}"
        );
    }
    let cost = |name: &str| {
        table
            .iter()
            .find(|row| row.name == name)
            .map(|row| (row.k.bytes, row.k.elements, row.v.bytes, row.v.elements))
    };
    assert_eq!(
        cost("int8"),
        Some((66, 64, 66, 64)),
        "`--kv int8`: int8 codes + fp16 scale per 64 values, 66 bytes a block (the help's 1,056 \
         bytes for a 1024-value cell), both sides"
    );
    assert_eq!(
        cost("fp16"),
        Some((2, 1, 2, 1)),
        "the f16 the engine caches at"
    );
    for word in ["q4_0", "q4", "k8v4"] {
        assert!(
            cost(word).is_none(),
            "{word} is the engine's word and no block is stated for it: unknown, never a guess"
        );
    }
    // The expert cache's words are the rule's reading, not a type: a count states experts, not
    // bytes, and the rule says so.
    assert_eq!(
        ExpertCache::stated("auto"),
        ExpertCache::Auto,
        "`auto` is the engine's own sizing"
    );
    assert_eq!(
        ExpertCache::stated("64"),
        ExpertCache::Count,
        "a number is no byte figure"
    );
    // The words of `--ple-io` as the engine's help defines them; anything else is not a word.
    assert_eq!(PleIo::stated("direct"), Some(PleIo::Direct));
    assert_eq!(PleIo::stated("mmap"), Some(PleIo::Mmap));
    assert_eq!(PleIo::stated("ram"), Some(PleIo::Ram));
    assert_eq!(PleIo::stated("RAM"), None);
}

#[test]
fn an_engine_with_no_cache_table_keeps_no_stated_type_sizeable() {
    // The words the table of each engine names, for the row of the fit that says which caches the
    // estimate can size: vLLM and FreeToken declare none, so a row that states a cache type of
    // their own is `unknown`; PolyStrata states none, so it caches at f16, the estimate's own
    // default.
    for kind in [
        BackendKind::PolyStrata,
        BackendKind::Vllm,
        BackendKind::FreeToken,
    ] {
        assert!(
            kind.spec().kv_types.is_empty(),
            "{kind:?} declares no cache type"
        );
    }
    assert!(!BackendKind::Strata.spec().kv_types.is_empty());
    assert!(
        BackendKind::Strata
            .spec()
            .knobs
            .iter()
            .any(|decl| (decl.knob, decl.field) == (Knob::Kv, "resident_tokens")),
        "the resident window is a field of the cache knob: the estimate's type reading skips it \
         because it takes a whole number, not a word of the table"
    );
}

#[test]
fn the_share_rule_carries_the_default_the_daemon_assumes_and_both_spellings() {
    // vLLM's `--gpu-memory-utilization` is no knob of Inference Brain: the row writes it and the
    // adapter passes it through. The rule names the flag in the dashed and the underscore
    // spelling vLLM's parser accepts, the engine's default, and the offload and the parallelism
    // flags beside it.
    let share = BackendKind::Vllm
        .capabilities()
        .fit
        .as_share()
        .expect("vLLM shares the card");
    assert_eq!(
        share.utilization,
        ["--gpu-memory-utilization", "--gpu_memory_utilization"]
    );
    assert_eq!(share.default_permille, 900, "vLLM's own default, 0.9");
    assert_eq!(share.offload, ["--cpu-offload-gb", "--cpu_offload_gb"]);
    assert!(share.parallel.contains(&"--tensor-parallel-size"));
    assert!(share.parallel.contains(&"-pp"));
    for flag in share
        .utilization
        .iter()
        .chain(share.offload)
        .chain(share.parallel)
    {
        assert!(
            BackendKind::Vllm
                .spec()
                .knobs
                .iter()
                .all(|decl| !decl.flags.contains(flag)),
            "`{flag}` is no knob row of the engine, so it is read off the built command"
        );
    }
}

#[test]
fn the_stream_rule_reads_gpu_as_an_index_and_the_placement_knobs_as_the_row_of_it() {
    // FreeToken's `--gpu` is a device index; the knob rows below it are what move weights.
    let stream = BackendKind::FreeToken
        .capabilities()
        .fit
        .as_stream()
        .expect("FreeToken is judged by the Stream rule");
    assert_eq!(stream.unsourced, ["--device"]);
    let knobs = BackendKind::FreeToken.spec().knobs;
    for field in stream.placement {
        assert!(
            knobs
                .iter()
                .any(|decl| (decl.knob, decl.field) == (field.knob, field.field)),
            "{} is a knob row of FreeToken",
            field.field
        );
    }
    let mut named: Vec<_> = stream
        .placement
        .iter()
        .chain([&stream.ple_backend])
        .map(|field| field.field)
        .collect();
    named.sort_unstable();
    assert_eq!(
        named,
        [
            "memory_ratio",
            "moe_cache_size",
            "moe_strategy",
            "ple_backend"
        ],
        "the four knobs the engine's table declares for placing weights"
    );
    for flag in stream.unsourced {
        assert!(
            knobs.iter().all(|decl| !decl.flags.contains(flag)),
            "`{flag}` is no knob row of the engine, so it is read off the built command"
        );
    }
}
