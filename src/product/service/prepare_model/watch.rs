//! What a prepare step shows while it runs and what it said when it failed.
//!
//! A step that fetches (`Run::download_bytes`, Strata's `mtp_fetch.py`, about 5 GB) has no bar of
//! its own: the tool writes into the folder of the file it makes. While it runs, the bytes below that
//! folder are the job's progress against the bytes the candidate states, once a second
//! ([`while_fetching`]), so the setup shows bytes and a percentage instead of "Working".
//!
//! A tool that fails says why on its own output, which goes to the job's log between the product's
//! own lines (`== …`); [`tool_words`] reads its last line back, so that the failure of an optional
//! step is told in the tool's words, raw.

use crate::product::jobs::JobHandle;
use crate::product::pairs::Run;
use crate::product::types::JobStage;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// How often the bytes of a fetching step are counted.
const EVERY: Duration = Duration::from_secs(1);

/// The deepest folder below the step's folder whose files are counted.
const DEPTH: usize = 4;

/// Runs `work`, the step `run`; when the step states what it fetches, its progress is the job's
/// while it runs. The counter is a scoped thread, joined before this returns.
pub(super) fn while_fetching<T>(run: &Run, job: &JobHandle, work: impl FnOnce() -> T) -> T {
    let (Some(total), Some(folder)) = (run.download_bytes, run.makes.parent()) else {
        return work();
    };
    let stop = AtomicBool::new(false);
    std::thread::scope(|scope| {
        scope.spawn(|| {
            while !stop.load(Ordering::Acquire) {
                let bytes = bytes_below(folder, DEPTH).min(total);
                job.progress(
                    JobStage::Downloading,
                    bytes,
                    Some(total),
                    format!("Fetching for {}", run.tool),
                );
                pause(&stop);
            }
        });
        let result = work();
        stop.store(true, Ordering::Release);
        result
    })
}

/// Waits [`EVERY`] in short slices, so that the end of the step is not held up by the counter.
fn pause(stop: &AtomicBool) {
    let slice = EVERY / 10;
    for _ in 0..10 {
        if stop.load(Ordering::Acquire) {
            return;
        }
        std::thread::sleep(slice);
    }
}

/// The bytes of the regular files below `folder`, `depth` levels deep; what cannot be read counts
/// nothing, and a link is not followed.
fn bytes_below(folder: &Path, depth: usize) -> u64 {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return 0;
    };
    entries
        .filter_map(Result::ok)
        .map(|entry| match entry.file_type() {
            Ok(kind) if kind.is_file() => entry.metadata().map_or(0, |meta| meta.len()),
            Ok(kind) if kind.is_dir() && depth > 0 => bytes_below(&entry.path(), depth - 1),
            _ => 0,
        })
        .fold(0, u64::saturating_add)
}

/// The last line a tool wrote to the job's log at `log` after the product's last "== Running"
/// line, that is not one of the product's own (`== …`); `None` when it wrote nothing.
pub(super) fn tool_words(log: &Path) -> Option<String> {
    let text = std::fs::read(log).ok()?;
    let tail = text.get(text.len().saturating_sub(64 * 1024)..)?;
    let text = String::from_utf8_lossy(tail);
    let after = text
        .rsplit_once("\n== Running ")
        .map_or(&*text, |(_, rest)| rest);
    after
        .lines()
        .skip(1)
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with("== "))
        .last()
        .map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::TempDir;

    #[test]
    fn the_tools_last_line_is_its_words_and_the_products_lines_are_not() {
        let temp = TempDir::new("prepare-tool-words");
        let log = temp.write(
            "job.log",
            "== Running fetch\nfetched 31 tensors\n== Check finished after 1 ms: OK\n\
             == Running python mtp_pack.py\n== Checking python (3600 s limit)\n\
             llama.cpp's gguf-py was not found. Set STRATA_GGUF_PY\n\n\
             == Check finished after 273 ms: python.exe stopped with exit code 1\n",
        );
        assert_eq!(
            tool_words(&log).as_deref(),
            Some("llama.cpp's gguf-py was not found. Set STRATA_GGUF_PY")
        );
        let quiet = temp.write("quiet.log", "== Running python x.py\n== Check finished\n");
        assert_eq!(tool_words(&quiet), None);
        assert_eq!(tool_words(&temp.join("absent.log")), None);
    }

    #[test]
    fn the_bytes_of_a_folder_count_its_files_below_it() {
        let temp = TempDir::new("prepare-bytes-below");
        temp.write("mtp/tensors/a.bin", vec![0_u8; 300]);
        temp.write("mtp/tensors/b.bin", vec![0_u8; 200]);
        temp.write("mtp/manifest.json", b"{}");
        assert_eq!(bytes_below(&temp.join("mtp"), DEPTH), 502);
        assert_eq!(
            bytes_below(&temp.join("mtp"), 0),
            2,
            "a depth of 0 counts its own files"
        );
        assert_eq!(bytes_below(&temp.join("gone"), DEPTH), 0);
    }
}
