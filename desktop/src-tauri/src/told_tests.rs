//! A line said once for as long as it stays the same (`told`): the first time, again when it
//! changes, never twice in a row, and again after the trouble was gone.

use crate::told::Told;

#[test]
fn a_line_is_said_the_first_time_and_not_again_while_it_stays_the_same() {
    let told = Told::new();

    assert!(told.fresh(Some("the catalog has a key the loader refuses")));
    assert!(!told.fresh(Some("the catalog has a key the loader refuses")));
    assert!(!told.fresh(Some("the catalog has a key the loader refuses")));
}

#[test]
fn another_line_is_said_and_then_held_back() {
    let told = Told::new();
    assert!(told.fresh(Some("one")));

    assert!(told.fresh(Some("another")));
    assert!(!told.fresh(Some("another")));
}

#[test]
fn no_line_says_nothing_and_makes_the_same_line_new_again() {
    let told = Told::new();
    assert!(!told.fresh(None), "nothing to say");
    assert!(told.fresh(Some("trouble")));
    assert!(!told.fresh(None), "the trouble is gone");

    assert!(told.fresh(Some("trouble")), "and it came back");
}
