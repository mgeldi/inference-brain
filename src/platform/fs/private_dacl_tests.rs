//! The access list of a private folder: set when it is missing, recognised when it stands, so that
//! a second call hands nothing down to the files below.
use super::*;
use crate::testkit::TempDir;

/// Whether `path` has the list `private_directory` gives.
fn stands(path: &Path) -> bool {
    use windows_sys::Win32::Security::GetSecurityDescriptorDacl;
    let wanted = descriptor().unwrap();
    let (mut present, mut dacl, mut defaulted) = (0, std::ptr::null_mut(), 0);
    // SAFETY: `wanted` is a live descriptor, and the out-parameters are live locals.
    let read =
        unsafe { GetSecurityDescriptorDacl(wanted.0, &mut present, &mut dacl, &mut defaulted) };
    assert!(read != 0 && present != 0 && !dacl.is_null());
    private_dacl::stands_already(&open_nofollow(path, true).unwrap(), dacl).unwrap()
}

#[test]
fn a_folder_that_only_inherits_is_made_private_and_then_known_as_such() {
    let temp = TempDir::new("private-dacl");
    let path = temp.join("data");
    std::fs::create_dir(&path).unwrap();
    assert!(!stands(&path), "it has the list of its parent");

    private_directory(&path).unwrap();
    assert!(stands(&path));
    private_directory(&path).unwrap();
    assert!(stands(&path));
}

#[test]
fn a_new_private_folder_has_the_list_from_the_start() {
    let temp = TempDir::new("private-dacl-new");
    let path = temp.join("a").join("b");
    private_directory(&path).unwrap();
    assert!(stands(&path) && stands(&temp.join("a")));
}

#[test]
fn a_file_of_another_list_below_a_private_folder_is_not_taken_for_private() {
    let temp = TempDir::new("private-dacl-inherited");
    let path = temp.join("data");
    private_directory(&path).unwrap();
    let inner = path.join("inner");
    std::fs::create_dir(&inner).unwrap();
    assert!(
        !stands(&inner),
        "the same person, but by inheritance and not protected"
    );
}
