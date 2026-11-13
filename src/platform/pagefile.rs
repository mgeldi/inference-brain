//! How far Windows may raise this PC's commit limit on its own: the one fact that decides whether,
//! and against what, the free commit is a limit.
//!
//! Windows grants memory against the commit limit, the installed memory plus the page files. A page
//! file the system manages grows when the charge reaches the limit and shrinks again afterwards
//! (measured on a 94 GiB host with a 32 GiB card: 6 to 20 GiB while the largest Strata model
//! started, the system stayed usable), so the free commit of the moment says nothing about a
//! launch there. A page file of a custom size grows too, but only up to its maximum: the commit a
//! launch can have is the free commit plus what the files may still grow by: their maxima less
//! what they take now (growth they already made is in the free commit). A fixed size, or no page
//! file, adds nothing.
//!
//! The setting is the `PagingFiles` value of the `Memory Management` key, one line per file:
//! `?:\pagefile.sys` (every drive managed by the system), `C:\pagefile.sys 0 0` or a bare path
//! (that file managed by the system), `C:\pagefile.sys <initial> <maximum>` in MiB (a custom size,
//! which grows up to its maximum). No line is no page file. It describes the setting of the next
//! boot, and it is kept once a read of it succeeds. Start at [`commit_limit`]; [`setting_of`] and
//! [`PagingSetting::limit`] are the platform-neutral rule over the lines.

/// The key of the page file's settings, below `HKEY_LOCAL_MACHINE`.
#[cfg(windows)]
const MEMORY_MANAGEMENT: &str =
    r"SYSTEM\CurrentControlSet\Control\Session Manager\Memory Management";

/// What the page files make of the commit limit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CommitLimit {
    /// No page file, or each of one fixed size: the free commit is the limit.
    #[cfg(any(windows, test))]
    Fixed,
    /// Custom sizes below their maxima: the limit may rise by this many bytes, and no further.
    #[cfg(any(windows, test))]
    GrowsBy(u64),
    /// A page file Windows manages, or a line the rule cannot read: no figure is a limit.
    #[cfg(any(windows, test))]
    Managed,
    /// The setting or the page files' size of the moment cannot be read, or the system has no
    /// commit limit of this kind.
    Unknown,
}

impl CommitLimit {
    /// The commit a launch can have against `available` bytes free now, where that is a limit.
    pub(crate) fn limiting(self, available: u64) -> Option<u64> {
        let growth = match self {
            #[cfg(any(windows, test))]
            Self::Fixed => Some(0),
            #[cfg(any(windows, test))]
            Self::GrowsBy(growth) => Some(growth),
            #[cfg(any(windows, test))]
            Self::Managed => None,
            Self::Unknown => None,
        };
        growth.map(|growth| available.saturating_add(growth))
    }
}

/// What the `PagingFiles` setting says, before the page files' size of the moment is known. The
/// rule is platform-neutral, so its tests run everywhere; only Windows has the setting to read.
#[cfg(any(windows, test))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PagingSetting {
    /// A page file Windows manages, or a line the rule cannot read: no figure is a limit.
    Managed,
    /// Files of a custom (or no) size: together they take at least `initial` and at most
    /// `maximum` bytes.
    Sized { initial: u64, maximum: u64 },
}

#[cfg(any(windows, test))]
impl PagingSetting {
    /// The commit limit while the page files take `current` bytes: a file that has already grown
    /// past its initial size has that growth in the free commit, so only what is left up to the
    /// maxima is added, and never more than the maxima less the initial sizes.
    pub(crate) fn limit(self, current: u64) -> CommitLimit {
        match self {
            Self::Managed => CommitLimit::Managed,
            Self::Sized { initial, maximum } => {
                match maximum.saturating_sub(current.max(initial)) {
                    0 => CommitLimit::Fixed,
                    growth => CommitLimit::GrowsBy(growth),
                }
            }
        }
    }
}

/// This PC's commit limit while its page files take `current` bytes (`None` when that is not
/// known). The setting is read until a read succeeds and then kept for the process, since it only
/// changes with the next boot; a read that fails answers `Unknown` and is tried again next time.
/// No other system has a commit limit of this kind: its hosts state `CommitLimit::Unknown`.
#[cfg(windows)]
pub(crate) fn commit_limit(current: Option<u64>) -> CommitLimit {
    current
        .zip(read_setting())
        .map_or(CommitLimit::Unknown, |(current, setting)| {
            setting.limit(current)
        })
}

/// The `PagingFiles` setting of this PC, kept once it was read; `None` while it cannot be read.
#[cfg(windows)]
fn read_setting() -> Option<PagingSetting> {
    static READ: std::sync::OnceLock<PagingSetting> = std::sync::OnceLock::new();
    if let Some(setting) = READ.get() {
        return Some(*setting);
    }
    let lines = super::windows::display::read_lines(MEMORY_MANAGEMENT, "PagingFiles")?;
    Some(*READ.get_or_init(|| setting_of(&lines)))
}

#[cfg(any(windows, test))]
const BYTES_PER_MIB: u64 = 1_048_576;

/// What the `PagingFiles` lines `lines` say: the sums of the initial sizes and of the maxima of
/// files of a custom size (a fixed size is both, no line is no page file); one file Windows
/// manages, or a line the rule cannot read, leaves no limit at all, so that a doubt never makes
/// the limit look smaller than it may become.
#[cfg(any(windows, test))]
pub(crate) fn setting_of(lines: &[String]) -> PagingSetting {
    let mib = |size: u64| size.saturating_mul(BYTES_PER_MIB);
    let (mut least, mut most) = (0_u64, 0_u64);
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
                least = least.saturating_add(mib(*initial));
                most = most.saturating_add(mib(*maximum));
            }
            _ => return PagingSetting::Managed,
        }
    }
    PagingSetting::Sized {
        initial: least,
        maximum: most,
    }
}

#[cfg(test)]
mod tests {
    use super::{BYTES_PER_MIB, CommitLimit, PagingSetting, setting_of};

    fn lines(text: &[&str]) -> Vec<String> {
        text.iter().map(|line| (*line).to_owned()).collect()
    }

    /// The limit of `lines` while every file is at its initial size.
    fn limit_of(lines: &[String]) -> CommitLimit {
        setting_of(lines).limit(0)
    }

    #[test]
    fn a_file_that_already_grew_adds_only_what_is_left_up_to_its_maximum() {
        // 2 GiB initial, 8 GiB at most, 5 GiB now: the 3 GiB it grew by are in the free commit.
        let setting = setting_of(&lines(&[r"C:\pagefile.sys 2048 8192"]));
        assert_eq!(
            setting,
            PagingSetting::Sized {
                initial: 2_048 * BYTES_PER_MIB,
                maximum: 8_192 * BYTES_PER_MIB
            }
        );
        assert_eq!(
            setting.limit(5_120 * BYTES_PER_MIB),
            CommitLimit::GrowsBy(3_072 * BYTES_PER_MIB)
        );
        assert_eq!(setting.limit(8_192 * BYTES_PER_MIB), CommitLimit::Fixed);
        // A reading below the initial sizes counts no more than the initial sizes allow.
        assert_eq!(
            setting.limit(1_024 * BYTES_PER_MIB),
            CommitLimit::GrowsBy(6_144 * BYTES_PER_MIB)
        );
        assert_eq!(
            setting_of(&lines(&[r"C:\pagefile.sys 0 0"])).limit(1),
            CommitLimit::Managed
        );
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
