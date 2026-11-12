//! How far Windows may raise this PC's commit limit on its own: the one fact that decides whether,
//! and against what, the free commit is a limit.
//!
//! Windows grants memory against the commit limit, the installed memory plus the page files. A page
//! file the system manages grows when the charge reaches the limit and shrinks again afterwards
//! (measured on a 94 GiB host with a 32 GiB card: 6 to 20 GiB while the largest Strata model
//! started, the system stayed usable), so the free commit of the moment says nothing about a
//! launch there. A page file of a custom size grows too, but only up to its maximum: the commit a
//! launch can have is the free commit plus what the files may still grow by. A fixed size, or no
//! page file, adds nothing.
//!
//! The setting is the `PagingFiles` value of the `Memory Management` key, one line per file:
//! `?:\pagefile.sys` (every drive managed by the system), `C:\pagefile.sys 0 0` or a bare path
//! (that file managed by the system), `C:\pagefile.sys <initial> <maximum>` in MiB (a custom size,
//! which grows up to its maximum). No line is no page file. It describes the setting of the next
//! boot, and it is read once per process. Start at [`commit_limit`]; [`limit_of`] is the
//! platform-neutral rule over the lines.

/// The key of the page file's settings, below `HKEY_LOCAL_MACHINE`.
#[cfg(windows)]
const MEMORY_MANAGEMENT: &str =
    r"SYSTEM\CurrentControlSet\Control\Session Manager\Memory Management";

/// What the page files make of the commit limit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CommitLimit {
    /// No page file, or each of one fixed size: the free commit is the limit.
    Fixed,
    /// Custom sizes below their maxima: the limit may rise by this many bytes, and no further.
    GrowsBy(u64),
    /// A page file Windows manages, or a line the rule cannot read: no figure is a limit.
    Managed,
    /// The setting cannot be read, or the system has no commit limit of this kind.
    Unknown,
}

impl CommitLimit {
    /// The commit a launch can have against `available` bytes free now, where that is a limit.
    pub(crate) fn limiting(self, available: u64) -> Option<u64> {
        match self {
            Self::Fixed => Some(available),
            Self::GrowsBy(growth) => Some(available.saturating_add(growth)),
            Self::Managed | Self::Unknown => None,
        }
    }
}

/// This PC's commit limit, as the setting has it: read once per process, since the setting only
/// changes with the next boot.
pub(crate) fn commit_limit() -> CommitLimit {
    #[cfg(windows)]
    {
        static READ: std::sync::OnceLock<CommitLimit> = std::sync::OnceLock::new();
        *READ.get_or_init(|| {
            super::windows::display::read_lines(MEMORY_MANAGEMENT, "PagingFiles")
                .map_or(CommitLimit::Unknown, |lines| limit_of(&lines))
        })
    }
    #[cfg(not(windows))]
    {
        CommitLimit::Unknown
    }
}

const BYTES_PER_MIB: u64 = 1_048_576;

/// What the `PagingFiles` lines `lines` make of the commit limit: each file of a custom size adds
/// what it may still grow by (its maximum less its initial size, the most it can be short of it);
/// one file Windows manages, or a line the rule cannot read, leaves no limit at all, so that a
/// doubt never makes the limit look smaller than it may become.
pub(crate) fn limit_of(lines: &[String]) -> CommitLimit {
    let mut growth = 0_u64;
    for line in lines {
        let parts: Vec<&str> = line.split_whitespace().collect();
        let sizes = parts.get(1..).map(|sizes| {
            sizes
                .iter()
                .map(|size| size.parse::<u64>().ok())
                .collect::<Vec<_>>()
        });
        match sizes.as_deref() {
            Some([Some(initial), Some(maximum)]) if *initial > 0 && initial <= maximum => {
                growth = growth.saturating_add((maximum - initial).saturating_mul(BYTES_PER_MIB));
            }
            _ => return CommitLimit::Managed,
        }
    }
    if growth == 0 {
        CommitLimit::Fixed
    } else {
        CommitLimit::GrowsBy(growth)
    }
}

#[cfg(test)]
mod tests {
    use super::{BYTES_PER_MIB, CommitLimit, limit_of};

    fn lines(text: &[&str]) -> Vec<String> {
        text.iter().map(|line| (*line).to_owned()).collect()
    }

    #[test]
    fn a_system_managed_page_file_leaves_no_limit() {
        for line in [
            r"?:\pagefile.sys",
            r"C:\pagefile.sys 0 0",
            r"C:\pagefile.sys",
        ] {
            assert_eq!(limit_of(&lines(&[line])), CommitLimit::Managed, "{line}");
        }
        assert_eq!(CommitLimit::Managed.limiting(1), None);
    }

    #[test]
    fn a_custom_size_below_its_maximum_grows_up_to_it_and_no_further() {
        let limit = limit_of(&lines(&[r"C:\pagefile.sys 2048 8192"]));
        assert_eq!(limit, CommitLimit::GrowsBy(6_144 * BYTES_PER_MIB));
        assert_eq!(limit.limiting(1_000), Some(1_000 + 6_144 * BYTES_PER_MIB));
    }

    #[test]
    fn one_fixed_size_or_none_fixes_the_limit() {
        assert_eq!(
            limit_of(&lines(&[r"C:\pagefile.sys 4096 4096"])),
            CommitLimit::Fixed
        );
        assert_eq!(limit_of(&[]), CommitLimit::Fixed);
        assert_eq!(CommitLimit::Fixed.limiting(7), Some(7));
    }

    #[test]
    fn the_growth_of_two_custom_files_adds_up_and_a_managed_one_leaves_no_limit() {
        let both = lines(&[r"C:\pagefile.sys 4096 4096", r"D:\pagefile.sys 1024 3072"]);
        assert_eq!(limit_of(&both), CommitLimit::GrowsBy(2_048 * BYTES_PER_MIB));
        let managed = lines(&[r"C:\pagefile.sys 4096 4096", r"D:\pagefile.sys 0 0"]);
        assert_eq!(limit_of(&managed), CommitLimit::Managed);
    }

    #[test]
    fn a_line_the_rule_cannot_read_leaves_no_limit_and_an_unread_setting_says_nothing() {
        assert_eq!(
            limit_of(&lines(&[r"C:\pagefile.sys big big"])),
            CommitLimit::Managed
        );
        assert_eq!(CommitLimit::Unknown.limiting(1), None);
    }
}
