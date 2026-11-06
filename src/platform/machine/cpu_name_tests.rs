//! The processor's name read from a `cpuinfo` text: the first `model name`, its spaces
//! collapsed, and nothing for a text that names none.
use super::cpuinfo_model_name;

#[test]
fn the_first_model_name_is_the_processor() {
    let text = "processor\t: 0\nvendor_id\t: AuthenticAMD\nmodel name\t: AMD Ryzen 7 9800X3D 8-Core Processor\n\n\
                processor\t: 1\nmodel name\t: AMD Ryzen 7 9800X3D 8-Core Processor\n";
    assert_eq!(
        cpuinfo_model_name(text).as_deref(),
        Some("AMD Ryzen 7 9800X3D 8-Core Processor")
    );
}

#[test]
fn runs_of_spaces_collapse() {
    let text = "model name\t:   Intel(R) Core(TM)   i7-8700 CPU @ 3.20GHz  \n";
    assert_eq!(
        cpuinfo_model_name(text).as_deref(),
        Some("Intel(R) Core(TM) i7-8700 CPU @ 3.20GHz")
    );
}

#[test]
fn a_text_without_a_model_name_names_nothing() {
    assert_eq!(
        cpuinfo_model_name("processor\t: 0\nBogoMIPS\t: 48.00\n"),
        None
    );
    assert_eq!(cpuinfo_model_name("model name\t:   \n"), None);
    assert_eq!(cpuinfo_model_name(""), None);
}
