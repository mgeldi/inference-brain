//! Migrating a v1 catalog text: `schema = 2` in front, renames by position, every other byte the
//! file's own, in whatever line endings the file has.
use super::migrate::{
    AppliedRename, MigrateError, PathUse, RenameKey, RenameTable, migrate_v1_to_v2,
};
use super::*;

/// A v1 catalog with comments, odd spacing and one row per profile shape. `legacy-profile` is a
/// synthetic spelling the reader does not know.
fn catalog() -> String {
    let settings = "# the catalog\n[settings]\ndefault_model = \"first\"\ndefault_preset = \"balanced\"\ndefault_port = 8081\nmodel_dir = \"models\"   # relative\n\n[backends.llama-cpp]\nkind = \"llama-cpp\"\nprogram = \"bin/llama-server\"\n\n[presets.balanced]\nargs = []\n\n";
    let rows = [
        ("first", "runtime_mode_profile = \"legacy-profile\""),
        (
            "second",
            "runtime_mode_profile = 'legacy-profile'   # single quotes",
        ),
        ("third", "runtime_mode_profile = \"qwen\""),
        ("fourth", "# no profile here"),
        ("fifth", "runtime_mode_profile   =   \"legacy-profile\""),
    ];
    let mut text = settings.to_owned();
    for (key, profile) in rows {
        text.push_str(&format!(
            "# {key}\n[[models]]\nkey = \"{key}\"\nfile = \"{key}.gguf\"\nalias = \"{key}\"\npurpose = \"test\"\ncontext = 4096\nquant = \"Q4\"\nkv = \"K=q8_0,V=q8_0\"\nbackend = \"raw llama.cpp\"\nbackend_kind = \"llama-cpp\"\nhint = \"test\"\n{profile}\nargs = [\n    \"--draft\", \"${{model_dir}}/draft.gguf\",   # kept\n    \"--temp=0.80\",\n]\n\n"
        ));
    }
    text
}

const RENAME_SPEC: &str = "runtime_mode_profile:legacy-profile=qwen40b";

/// A path `Path::is_absolute` accepts on the target, spelled with slashes so that it also fits a
/// TOML basic string: `C:/srv/models` on Windows, `/srv/models` elsewhere. `Path` answers for the
/// host the test runs on, so a unix-rooted value counts as relative on Windows and would be
/// listed as one of the catalog's own.
fn absolute_path(rest: &str) -> String {
    if cfg!(windows) {
        format!("C:/{rest}")
    } else {
        format!("/{rest}")
    }
}

fn rename() -> RenameTable {
    RenameTable::from_specs(&[RENAME_SPEC.to_owned()]).unwrap()
}

/// The catalog with its old spelling already renamed, which the reader accepts.
fn loadable() -> String {
    catalog().replace("legacy-profile", "qwen40b")
}

#[test]
fn migrate_prepends_schema_and_keeps_every_other_byte() {
    let original = loadable();

    let migration = migrate_v1_to_v2(&original, &RenameTable::default()).unwrap();

    assert_eq!(migration.text, format!("schema = 2\n\n{original}"));
    assert_eq!((migration.rows, migration.untouched_rows), (5, 5));
    assert!(migration.renames.is_empty());
    // The migrated catalog is the same catalog: every row loads with the same fields.
    let before = parse_config(&original).unwrap();
    let after = parse_config(&migration.text).unwrap();
    assert_eq!(before, after);
}

#[test]
fn a_rename_applies_only_to_matching_values_and_is_reported() {
    let original = catalog();

    let migration = migrate_v1_to_v2(&original, &rename()).unwrap();

    // Only the three values changed; quotes, spacing and the comment beside them are the file's.
    assert_eq!(
        migration.text,
        format!(
            "schema = 2\n\n{}",
            original.replace("legacy-profile", "qwen40b")
        )
    );
    assert!(
        migration
            .text
            .contains("runtime_mode_profile = 'qwen40b'   # single quotes")
    );
    assert!(
        migration
            .text
            .contains("runtime_mode_profile   =   \"qwen40b\"")
    );
    assert_eq!(
        migration.renames,
        [AppliedRename {
            key: RenameKey::RuntimeModeProfile,
            from: "legacy-profile".to_owned(),
            to: "qwen40b".to_owned(),
            rows: 3,
        }]
    );
    assert_eq!((migration.rows, migration.untouched_rows), (5, 2));
    let after = parse_config(&migration.text).unwrap();
    assert_eq!(
        after.model("first").unwrap().runtime_mode_profile,
        Some(RuntimeModeProfile::BuiltIn(BuiltInProfile::Qwen40b))
    );
    assert_eq!(
        after.model("third").unwrap().runtime_mode_profile,
        Some(RuntimeModeProfile::BuiltIn(BuiltInProfile::Qwen))
    );
}

#[test]
fn a_catalog_with_an_unknown_spelling_does_not_migrate_without_the_rename() {
    let error = migrate_v1_to_v2(&catalog(), &RenameTable::default()).unwrap_err();

    assert!(matches!(error, MigrateError::NotLoadable(_)), "{error:?}");
    assert!(error.to_string().contains("legacy-profile"), "{error}");
}

#[test]
fn a_v2_input_is_refused_as_already_migrated() {
    for header in ["schema = 2\n", "schema = 1\n", "# lead\nschema = 3\n"] {
        let error = migrate_v1_to_v2(&format!("{header}{}", loadable()), &RenameTable::default())
            .unwrap_err();

        assert!(
            matches!(error, MigrateError::AlreadyMigrated),
            "{header:?}: {error:?}"
        );
    }
}

#[test]
fn an_unknown_rename_key_is_refused() {
    for spec in ["name:a=b", "runtime-mode-profile:a=b", ":a=b"] {
        let error = RenameTable::from_specs(&[spec.to_owned()]).unwrap_err();

        assert!(
            matches!(error, MigrateError::UnknownRenameKey { .. }),
            "{spec}: {error:?}"
        );
    }
    let error = RenameTable::from_specs(&["name:a=b".to_owned()]).unwrap_err();
    assert_eq!(
        error.to_string(),
        "unknown rename key `name`; the keys are runtime_mode_profile"
    );
}

#[test]
fn a_malformed_or_unsafe_rename_is_refused() {
    for spec in [
        "runtime_mode_profile",
        "runtime_mode_profile:a",
        "runtime_mode_profile:=b",
    ] {
        let error = RenameTable::from_specs(&[spec.to_owned()]).unwrap_err();
        assert!(
            matches!(error, MigrateError::BadRename { .. }),
            "{spec}: {error:?}"
        );
    }
    for target in ["has space", "q\"x", "line\nbreak", ""] {
        let spec = format!("runtime_mode_profile:old={target}");
        let error = RenameTable::from_specs(&[spec]).unwrap_err();
        assert!(
            matches!(error, MigrateError::RenameTarget { .. }),
            "{target:?}: {error:?}"
        );
    }
    let error = RenameTable::from_specs(&[
        "runtime_mode_profile:a=qwen".to_owned(),
        "runtime_mode_profile:a=qwen38".to_owned(),
    ])
    .unwrap_err();
    assert!(
        matches!(error, MigrateError::ConflictingRename { .. }),
        "{error:?}"
    );
    // The same rename twice is one rename.
    assert!(
        RenameTable::from_specs(&[
            "runtime_mode_profile:a=qwen".to_owned(),
            "runtime_mode_profile:a=qwen".to_owned(),
        ])
        .is_ok()
    );
}

#[test]
fn a_syntax_error_and_an_unloadable_result_are_refused_with_their_reasons() {
    let error = migrate_v1_to_v2("[settings\n", &RenameTable::default()).unwrap_err();
    assert!(matches!(error, MigrateError::Parse(_)), "{error:?}");
    assert!(
        error
            .to_string()
            .starts_with("parse catalog: TOML parse error"),
        "{error}"
    );

    let error = migrate_v1_to_v2("[[models]]\nkey = 'x'\n", &RenameTable::default()).unwrap_err();
    assert!(matches!(error, MigrateError::NotLoadable(_)), "{error:?}");
    assert!(
        error
            .to_string()
            .starts_with("the catalog would not load once renamed: "),
        "{error}"
    );
}

/// The same catalog in each framing a file can have. The migration keeps the framing: the
/// `schema = 2` line comes after a byte order mark, in the file's own line ending, and a value
/// that is renamed is replaced alone.
#[test]
fn schema_goes_after_a_byte_order_mark_in_the_files_own_line_ending() {
    let lf = catalog().replace("hint = \"test\"\n", "hint = \"\"\"\nl1\nl2\"\"\"\n");
    assert!(parse_config(&lf.replace("legacy-profile", "qwen40b")).is_ok());
    let crlf = lf.replace('\n', "\r\n");
    for (name, original, eol, mark) in [
        ("LF", lf.clone(), "\n", ""),
        ("CRLF with a multi-line string", crlf.clone(), "\r\n", ""),
        ("BOM", format!("\u{feff}{lf}"), "\n", "\u{feff}"),
        (
            "BOM and CRLF",
            format!("\u{feff}{crlf}"),
            "\r\n",
            "\u{feff}",
        ),
        ("no trailing newline", lf.trim_end().to_owned(), "\n", ""),
    ] {
        let migration = migrate_v1_to_v2(&original, &rename())
            .unwrap_or_else(|error| panic!("{name}: {error}"));

        let body = original.strip_prefix('\u{feff}').unwrap_or(&original);
        let expected = format!(
            "{mark}schema = 2{eol}{eol}{}",
            body.replace("legacy-profile", "qwen40b")
        );
        assert_eq!(migration.text, expected, "{name}");
    }
}

#[test]
fn a_file_a_render_would_change_is_refused_and_nothing_is_produced() {
    let lf = loadable();
    for (name, original) in [
        (
            "mixed endings",
            lf.replacen("# the catalog\n", "# the catalog\r\n", 1),
        ),
        (
            "an LF-only string in a CRLF file",
            lf.replace('\n', "\r\n")
                .replace("hint = \"test\"\r\n", "hint = \"\"\"\nl1\nl2\"\"\"\r\n"),
        ),
    ] {
        let error = migrate_v1_to_v2(&original, &RenameTable::default()).unwrap_err();

        assert!(
            matches!(error, MigrateError::NotRewritable),
            "{name}: {error:?}"
        );
    }
}

#[test]
fn a_roles_table_migrates_like_any_other_byte() {
    let original = format!("{}\n[roles]\ncoder = {{ model = \"first\" }}\n", loadable());

    let migration = migrate_v1_to_v2(&original, &RenameTable::default()).unwrap();

    assert_eq!(migration.text, format!("schema = 2\n\n{original}"));
    assert_eq!(parse_config(&migration.text).unwrap().roles.len(), 1);
}

#[test]
fn the_error_texts_are_pinned() {
    for (error, text) in [
        (
            MigrateError::AlreadyMigrated,
            "the catalog already has a `schema` key: only a v1 catalog, which has none, is migrated",
        ),
        (
            MigrateError::BadRename {
                spec: "x".to_owned(),
            },
            "expected --rename KEY:OLD=NEW, got `x`",
        ),
        (
            MigrateError::ConflictingRename {
                key: "runtime_mode_profile",
                from: "a".to_owned(),
            },
            "`a` is renamed to two different values of runtime_mode_profile",
        ),
        (
            MigrateError::MigratedNotLoadable(Box::new(ConfigError::EmptyModelKey)),
            "the migrated catalog would not load: model key must not be empty",
        ),
        (
            MigrateError::NotLoadable(Box::new(ConfigError::EmptyModelKey)),
            "the catalog would not load once renamed: model key must not be empty",
        ),
        (
            MigrateError::NotRewritable,
            "the catalog would not come back byte for byte from a rewrite (mixed line endings, or a multi-line string whose line endings differ from the file's); make them uniform first",
        ),
    ] {
        assert_eq!(error.to_string(), text);
    }
}

/// The refusal cites the lines of the file the person has, not of a text with `schema = 2` in
/// front of it, and a file that was never a valid v1 catalog is not migrated.
#[test]
fn a_refusal_cites_the_lines_of_the_input_and_a_v1_invalid_file_is_refused() {
    let original = loadable().replacen("context = 4096", "context = \"big\"", 1);
    let line = original
        .lines()
        .position(|line| line == "context = \"big\"")
        .unwrap()
        + 1;

    let error = migrate_v1_to_v2(&original, &RenameTable::default()).unwrap_err();

    assert!(matches!(error, MigrateError::NotLoadable(_)), "{error:?}");
    assert!(
        error.to_string().contains(&format!("line {line},")),
        "{line}: {error}"
    );

    // A profile table needs `schema = 2`: the file is not a v1 catalog, whatever it holds.
    let profile = format!("{}[models.profile]\nslots = 2\n", loadable());
    let error = migrate_v1_to_v2(&profile, &RenameTable::default()).unwrap_err();
    assert!(
        matches!(&error, MigrateError::NotLoadable(source) if matches!(**source, ConfigError::ProfileInV1File)),
        "{error:?}"
    );
}

/// The spelling in a comment, in another key, as part of another value and in a commented-out key
/// is not a profile value: only the real values change.
#[test]
fn a_rename_leaves_a_look_alike_where_it_is() {
    let original = catalog().replacen(
        "hint = \"test\"\n",
        "hint = \"legacy-profile in a hint\"   # legacy-profile\n# runtime_mode_profile = \"legacy-profile\"\n",
        2,
    ) + "# a last note: runtime_mode_profile = 'legacy-profile'\n";
    let original = original.replacen("purpose = \"test\"", "purpose = \"xlegacy-profile\"", 1);

    let migration = migrate_v1_to_v2(&original, &rename()).unwrap();

    let expected = original
        .replace(
            "runtime_mode_profile = \"legacy-profile\"\nargs",
            "runtime_mode_profile = \"qwen40b\"\nargs",
        )
        .replace(
            "runtime_mode_profile = 'legacy-profile'   # single quotes",
            "runtime_mode_profile = 'qwen40b'   # single quotes",
        )
        .replace(
            "runtime_mode_profile   =   \"legacy-profile\"",
            "runtime_mode_profile   =   \"qwen40b\"",
        );
    assert_eq!(migration.text, format!("schema = 2\n\n{expected}"));
    assert_eq!(migration.renames[0].rows, 3);
    assert!(
        migration
            .text
            .contains("# runtime_mode_profile = \"legacy-profile\"")
    );
    assert!(migration.text.contains("\"xlegacy-profile\""));
    assert!(migration.text.contains("legacy-profile in a hint"));
}

#[test]
fn a_rule_that_matched_no_row_is_reported_with_none() {
    let table = RenameTable::from_specs(&[
        RENAME_SPEC.to_owned(),
        "runtime_mode_profile:typo=qwen".to_owned(),
    ])
    .unwrap();

    let migration = migrate_v1_to_v2(&catalog(), &table).unwrap();

    let rows: Vec<_> = migration
        .renames
        .iter()
        .map(|rename| (rename.from.as_str(), rename.rows))
        .collect();
    assert_eq!(rows, [("legacy-profile", 3), ("typo", 0)]);
}

#[test]
fn what_resolves_beside_the_catalog_is_listed() {
    let runtime_dir = absolute_path("abs/runtime");
    let model_dir = absolute_path("srv/models");
    let draft_dir = absolute_path("abs");
    let original = loadable()
        .replacen("${model_dir}/draft.gguf", "${config_dir}/draft.gguf", 1)
        .replacen(
            "program = \"bin/llama-server\"\n",
            &format!("program = \"bin/llama-server\"\nruntime_dir = \"{runtime_dir}\"\n"),
            1,
        );

    let migration = migrate_v1_to_v2(&original, &RenameTable::default()).unwrap();

    assert_eq!(
        migration.path_uses,
        [
            PathUse::Relative {
                place: "settings.model_dir".to_owned(),
                value: "models".to_owned()
            },
            PathUse::Relative {
                place: "backends.llama-cpp.program".to_owned(),
                value: "bin/llama-server".to_owned()
            },
            PathUse::ConfigDir {
                model: "first".to_owned()
            },
        ]
    );
    assert_eq!(
        migration.path_uses[0].to_string(),
        "settings.model_dir = \"models\" is relative to the catalog"
    );
    assert_eq!(
        migration.path_uses[2].to_string(),
        "model `first` uses ${config_dir} in its arguments"
    );
    // Absolute paths and `~` are nobody's to warn about.
    let absolute = original
        .replace(
            "model_dir = \"models\"",
            &format!("model_dir = \"{model_dir}\""),
        )
        .replace(
            "program = \"bin/llama-server\"",
            "program = \"~/bin/llama-server\"",
        )
        .replace("${config_dir}", &draft_dir);
    assert!(
        migrate_v1_to_v2(&absolute, &RenameTable::default())
            .unwrap()
            .path_uses
            .is_empty()
    );
}
