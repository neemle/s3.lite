use tokio::sync::mpsc;
use crate::erasure_multipart_listing::scan_candidate::ScanCandidate;

pub type ScanJobs = tokio::sync::Mutex<mpsc::Receiver<ScanCandidate>>;
