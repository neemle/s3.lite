//! PORT OF go-src/cmd/erasure-multipart-listing.go (404 lines)

#![warn(unused_must_use)]

#[cfg(test)]
mod scan_tests;

#[cfg(test)]
mod scan_unit_tests;
#[cfg(test)]
mod candidate_coverage_tests;

mod constants;
mod multipart_scan;
mod multipart_scan_set;
mod multipart_scan_start;
mod erasure_objects_erasure_multipart_listing1;
mod disk_list;
mod candidate_read;
mod candidate_reader;
mod scan_progress;
mod scan_candidate;
mod scan_jobs;
mod erasure_objects_erasure_multipart_listing2;

pub use constants::MULTIPART_SCAN_ENTRY_LIMIT;
pub use multipart_scan::MultipartScan;
pub use multipart_scan_set::MultipartScanSet;
pub use multipart_scan_start::{multipart_legacy_identity, scan_stored_multipart_uploads, start_multipart_scan};
pub use erasure_objects_erasure_multipart_listing1::ErasureObjectsErasureMultipartListing1;
pub use candidate_read::CandidateRead;
pub use candidate_reader::CandidateReader;
pub use scan_progress::ScanProgress;
pub use scan_candidate::ScanCandidate;
pub use scan_jobs::ScanJobs;
pub use erasure_objects_erasure_multipart_listing2::ErasureObjectsErasureMultipartListing2;
