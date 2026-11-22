//! `ScannerService`: what the data scanner reads from the process, as explicit handles instead of process-wide reads.
//!
//! The scanner runs on the drives of every node but takes the cluster-wide leader lock first, so only one runs per
//! cluster. It counts, times and throttles itself through the scanner state (metrics, sleeper, excess limits) and looks
//! for work to heal through the heal state (the background heal sequence). A service value is two references into the
//! process state and one into the leader lock slot, so it is `Copy`; the entry points ([`initDataScanner`],
//! `xlStorageNSScanner`) build it once with [`ScannerService::of`] and hand it down.
#![warn(unused_must_use)]
use s3lite_ctx::Ctx;
use std::time::Duration;


