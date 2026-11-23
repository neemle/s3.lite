//! Every call of the remote drive (`StorageAPI` of `StorageRESTClient`): what it sends over the grid or REST, what it
//! makes of the answer, and what it does when the peer says no. The client is always used through the trait object the
//! erasure sets hold.

// Registers one unary drive call that records its parameters in a list and answers `answer`.
macro_rules! serve {
    ($grid:expr, $rpc:expr, $record:expr, $verdict:expr) => {{
        let seen = Arc::new(Mutex::new(Vec::new()));
        let log = seen.clone();
        let verdict = $verdict.clone();
        $rpc.register_handler(
            &$grid.managers[1],
            Arc::new(move |parameters| {
                log.lock().unwrap().push($record(parameters));
                (grib(), verdict.lock().unwrap().clone().and_then(fail_with))
            }),
            &[DISK],
        )
        .unwrap();
        seen
    }};
}

mod constants;
mod serve_metadata;
mod scanner_rest;
mod error_answer;
mod call_log;
mod verdict;
mod metadata_logs;

use constants::{DISK, REST_DISK};
use serve_metadata::{ns_scanner_answer, pair, register_check_parts, register_list_dir, typed};
use scanner_rest::{check_failed_bulk_calls, check_failed_file_reads, check_failed_part_reads, error_answers};
use call_log::{CallLog};
use verdict::{Verdict};
use metadata_logs::{MetadataLogs};
