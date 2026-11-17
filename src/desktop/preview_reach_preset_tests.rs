//! Whose rope words a row reads as managed: only the row's own (its typed profile or its own
//! arguments), because going back takes out exactly those. The same words stated by a preset stay
//! in effect whatever the slider does, so the row reads `custom` and the slider moves the memory
//! only; the page then says the words are set by hand and offers nothing on top of them.

use super::preview_reach::ReachRow;
use super::preview_reach_tests::{RAW_WINDOW, case, swift};

const YARN_TWO: &str =
    r#"args = ["--rope-scaling", "yarn", "--rope-scale", "2", "--yarn-orig-ctx", "262144"]"#;

#[test]
fn rope_words_a_preset_states_are_not_the_rows_own_so_the_row_is_custom() {
    let case = case(&swift(), RAW_WINDOW);
    let text = std::fs::read_to_string(&case.catalog).expect("the catalog");
    assert!(text.contains("[presets.balanced]\nargs = []"));
    std::fs::write(
        &case.catalog,
        text.replace(
            "[presets.balanced]\nargs = []",
            &format!("[presets.balanced]\n{YARN_TWO}"),
        ),
    )
    .expect("the catalog with a preset that scales");
    let preview = case.try_preview("plain", &[]).expect("previews");
    let reach = preview.context_reach.as_ref().expect("a length");
    assert_eq!(
        reach.row,
        ReachRow::Custom,
        "going back takes out the row's words, never the preset's"
    );
    assert_eq!(reach.extension, None, "nothing is offered on top of them");
    assert!(reach.family.is_some(), "the model is still named");
    let ceiling = preview.max_context.expect("a length");
    assert_eq!(
        (ceiling.tokens, ceiling.widened_by_rope_scaling),
        (524_288, true),
        "the words still count for the ceiling, as before"
    );
}

#[test]
fn the_same_words_on_the_row_itself_stay_managed() {
    let case = case(&swift(), RAW_WINDOW);
    let preview = case.try_preview("half", &[]).expect("previews");
    assert_eq!(
        preview.context_reach.expect("a length").row,
        ReachRow::Managed
    );
}
