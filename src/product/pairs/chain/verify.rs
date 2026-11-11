//! The check of a model file that is already in the models folder: a file of the right size is this
//! model only when its SHA-256 is the one the hub publishes, as a download is held to it. The
//! file is read in the chain's own thread (never the window's), in the steps the downloader's
//! digest uses, and shown as the "Verifying" stage with the bytes read so far, so that a file of
//! many gigabytes is not a silent wait; a cancel of the driver stops the read. A file that does
//! not match is left as it is: the caller refuses it, nothing here deletes.

use super::Chain;
use crate::product::archive::digest_of;
use crate::product::jobs::JobHandle;
use crate::product::pairs::progress::{FailBecause, PartState, SetupPart};
use crate::product::types::JobStage;
use crate::product::{Cancelled, ProductError};
use std::io::Read;
use std::path::Path;

/// How many bytes pass between two reports of progress.
const REPORT_EVERY: u64 = 32 * 1024 * 1024;

/// A reader that tells the driver job how much of the file it has given out.
struct Reporting<'a> {
    file: std::fs::File,
    job: &'a JobHandle,
    /// Bytes read, and the bytes already reported.
    read: (u64, u64),
    /// The bytes of the earlier files of the part, and of all of them.
    span: (u64, u64),
}

impl Read for Reporting<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        let count = self.file.read(buffer)?;
        self.read.0 += count as u64;
        if self.read.0 - self.read.1 >= REPORT_EVERY {
            self.read.1 = self.read.0;
            self.job.progress(
                JobStage::Verifying,
                self.span.0 + self.read.0,
                Some(self.span.1),
                "Checking the files already here",
            );
        }
        Ok(count)
    }
}

impl Chain<'_> {
    /// Whether the file at `target`, of `size` bytes, has `sha256`. An unreadable file fails the part
    /// (`Download`); a cancel ends the chain cancelled.
    pub(super) fn holds(
        &mut self,
        target: &Path,
        size: u64,
        sha256: &str,
    ) -> Result<bool, ProductError> {
        let part = SetupPart::Model;
        let file = std::fs::File::open(target)
            .map_err(|error| self.fail(part, FailBecause::Download, error.to_string()))?;
        let total = self.span.1.unwrap_or(size);
        let reading = Reporting {
            file,
            job: self.driver,
            read: (0, 0),
            span: (self.span.0, total),
        };
        let driver = self.driver;
        match digest_of(reading, || driver.is_cancelled()) {
            Ok(Some(found)) => Ok(found.eq_ignore_ascii_case(sha256)),
            Ok(None) => {
                self.settle(part, PartState::Cancelled);
                Err(Cancelled.into())
            }
            Err(error) => Err(self.fail(part, FailBecause::Download, error.to_string())),
        }
    }
}
