//! Whether Windows may grow the page file on its own: the one fact that decides whether the free
//! commit is a limit at all.
//!
//! Windows grants memory against the commit limit, the installed memory plus the page files. A page
//! file the system manages grows when the charge reaches the limit and shrinks again afterwards
//! (measured on a 94 GiB host with a 32 GiB card: 6 to 20 GiB while the largest Strata model
//! started, the system stayed usable), so the free commit of the moment says nothing about a
//! launch there. Only a page file of a fixed size, or none, makes the limit fixed.
//!
//! The setting is the `PagingFiles` value of the `Memory Management` key, one line per file:
//! `?:\pagefile.sys` (every drive managed by the system), `C:\pagefile.sys 0 0` or a bare path
//! (that file managed by the system), `C:\pagefile.sys <initial> <maximum>` in MiB (a custom size,
//! which grows up to its maximum). No line is no page file. Start at [`commit_limit_fixed`];
//! [`fixed_by`] is the platform-neutral rule over the lines.

/// The key of the page file's settings, below `HKEY_LOCAL_MACHINE`.
#[cfg(windows)]
const MEMORY_MANAGEMENT: &str =
    r"SYSTEM\CurrentControlSet\Control\Session Manager\Memory Management";

/// Whether this PC's commit limit is fixed: `Some(true)` for a page file of one fixed size or none,
/// `Some(false)` where Windows may grow one, `None` where the setting cannot be read (and on any
/// other system, which has no commit limit of this kind).
pub(crate) fn commit_limit_fixed() -> Option<bool> {
    #[cfg(windows)]
    {
        let lines = super::windows::display::read_lines(MEMORY_MANAGEMENT, "PagingFiles")?;
        Some(fixed_by(&lines))
    }
    #[cfg(not(windows))]
    {
        None
    }
}

/// Whether the `PagingFiles` lines `lines` fix the commit limit: no page file, or each file of a
/// custom size whose initial and maximum are the same. A line the rule cannot read counts as one
/// that may grow, so that a doubt never makes the limit look fixed.
pub(crate) fn fixed_by(lines: &[String]) -> bool {
    lines.iter().all(|line| {
        let parts: Vec<&str> = line.split_whitespace().collect();
        let sizes = parts
            .get(1..)
            .map(|sizes| sizes.iter().map(|size| size.parse::<u64>().ok()).collect::<Vec<_>>());
        matches!(sizes.as_deref(), Some([Some(initial), Some(maximum)]) if *initial > 0 && initial == maximum)
    })
}

#[cfg(test)]
mod tests {
    use super::fixed_by;

    fn lines(text: &[&str]) -> Vec<String> {
        text.iter().map(|line| (*line).to_owned()).collect()
    }

    #[test]
    fn a_system_managed_page_file_may_grow() {
        assert!(!fixed_by(&lines(&[r"?:\pagefile.sys"])));
        assert!(!fixed_by(&lines(&[r"C:\pagefile.sys 0 0"])));
        assert!(!fixed_by(&lines(&[r"C:\pagefile.sys"])));
    }

    #[test]
    fn a_custom_size_below_its_maximum_may_grow() {
        assert!(!fixed_by(&lines(&[r"C:\pagefile.sys 4096 16384"])));
    }

    #[test]
    fn one_fixed_size_or_none_fixes_the_limit() {
        assert!(fixed_by(&lines(&[r"C:\pagefile.sys 4096 4096"])));
        assert!(fixed_by(&[]));
    }

    #[test]
    fn one_growing_file_beside_a_fixed_one_may_grow() {
        let both = lines(&[r"C:\pagefile.sys 4096 4096", r"D:\pagefile.sys 0 0"]);
        assert!(!fixed_by(&both));
    }

    #[test]
    fn a_line_the_rule_cannot_read_may_grow() {
        assert!(!fixed_by(&lines(&[r"C:\pagefile.sys big big"])));
    }
}
