//! Services around the object layer that have no lane of their own: the tier configuration manager and its warm backends
//! (an in-memory S3 on a loopback listener plays the remote tier), the tier journal, the drive scan, the Veeam objects and
//! the first-start bootstrap. Every test builds a real node (`s3lite_testkit::services_server::TestServer`).
#![recursion_limit = "512"]
mod drive_scan;
mod first_start;
mod memory_s3;
mod tier_bed;
mod tier_manager;
mod veeam;
mod warm_backends;
