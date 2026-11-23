use crate::prelude::*;
use crate::*;
use crate::erasure_multipart_listing::multipart_scan_set::MultipartScanSet;
use crate::erasure_multipart_listing::candidate_read::CandidateRead;

/// The work of the scan workers of one set: the first error, the report of the set and the uploads found.
pub struct ScanProgress {
    pub(super) error: Option<Error>,
    pub(super) report: MultipartScanSet,
    pub(super) uploads: Vec<MultipartInfo>,
}

impl ScanProgress {
pub(super) fn record(&mut self, read: Result<CandidateRead>, preflight: bool) {
        let (upload, found, legacy) = match read {
            Ok(read) => read,
            // The candidate vanished while it was read.
            Err(err) if s3lite_errkit::has(&err, &StorageError::FileNotFound) || s3lite_errkit::has(&err, &StorageError::FileVersionNotFound) => return,
            Err(err) => {
                if self.error.is_none() {
                    self.error = Some(err);
                }
                return;
            }
        };
        if legacy {
            self.report.legacy_uploads += 1;
            if timestamp_is_zero(&self.report.oldest_legacy) || upload.initiated < self.report.oldest_legacy {
                self.report.oldest_legacy = upload.initiated;
            }
        } else if found && !preflight {
            self.uploads.push(upload);
        }
    }
}
