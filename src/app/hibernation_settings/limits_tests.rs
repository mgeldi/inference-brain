//! The answers the form accepts, and how one question is asked.
use super::*;
use std::io::Cursor;

#[test]
fn on_and_off_have_the_spellings_the_form_documents() {
    for on in ["on", "yes", "true"] {
        assert!(parse_on_off(on).unwrap(), "{on}");
    }
    for off in ["off", "no", "false"] {
        assert!(!parse_on_off(off).unwrap(), "{off}");
    }
    assert!(matches!(parse_on_off("maybe"), Err(InvalidAnswer::OnOrOff)));
}

#[test]
fn minutes_are_positive_whole_numbers_that_fit_as_seconds() {
    assert_eq!(parse_minutes("37").unwrap(), 37);
    assert!(matches!(parse_minutes("0"), Err(InvalidAnswer::Minutes)));
    assert!(matches!(
        parse_minutes(&u64::MAX.to_string()),
        Err(InvalidAnswer::Minutes)
    ));
    for invalid in ["-1", "1.5", "x", ""] {
        assert!(
            matches!(
                parse_minutes(invalid),
                Err(InvalidAnswer::PositiveWholeNumber)
            ),
            "{invalid:?}"
        );
    }
}

#[test]
fn a_count_is_a_positive_whole_number() {
    assert_eq!(parse_positive_count("11").unwrap(), 11);
    for invalid in ["0", "-1", "2.5", "many"] {
        assert!(
            matches!(
                parse_positive_count(invalid),
                Err(InvalidAnswer::PositiveWholeNumber)
            ),
            "{invalid}"
        );
    }
}

#[test]
fn unload_and_keep_name_the_unsupported_backend_policy() {
    assert_eq!(
        parse_unload_or_keep("unload").unwrap(),
        UnsupportedBackendPolicy::Unload
    );
    for keep in ["keep", "keep_loaded"] {
        assert_eq!(
            parse_unload_or_keep(keep).unwrap(),
            UnsupportedBackendPolicy::KeepLoaded
        );
    }
    assert!(matches!(
        parse_unload_or_keep("other"),
        Err(InvalidAnswer::UnloadOrKeep)
    ));
}

fn ask(input: &str) -> (Result<Option<u64>, AppError>, String) {
    let mut reader = Cursor::new(input.to_owned());
    let mut written = Vec::new();
    let answer = Form {
        input: &mut reader,
        output: &mut written,
    }
    .idle_minutes(30);
    (answer, String::from_utf8(written).unwrap())
}

#[test]
fn a_question_shows_the_current_value_and_a_blank_answer_keeps_it() {
    let (answer, shown) = ask("\n");
    assert_eq!(answer.unwrap(), Some(30));
    assert_eq!(shown, "Idle timeout (minutes) [30]: ");
}

#[test]
fn a_bad_answer_is_explained_and_asked_again() {
    let (answer, shown) = ask("0\nsoon\n45\n");
    assert_eq!(answer.unwrap(), Some(45));
    assert_eq!(shown.matches("Try again.").count(), 2, "{shown}");
}

#[test]
fn cancel_in_any_case_and_the_end_of_input_leave_the_form() {
    for leaving in ["cancel\n", "CANCEL\n", ""] {
        assert_eq!(ask(leaving).0.unwrap(), None, "{leaving:?}");
    }
}
