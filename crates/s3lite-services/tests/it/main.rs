//! Behaviour tests of the services that need real drives: one test binary, with a server fixture ([`support::TestServer`]:
//! pools of temporary drives under the real object layer and the service shells of the boot) and a single erasure set whose
//! drives can fail ([`drive_set::DriveSet`]).
mod config;
mod config_apply;
mod config_store;
mod config_validation;
mod console_logger;
mod drive_set;
mod erasure_set;
mod faulty_drive;
mod healing;
mod multipart;
mod multipart_listing;
mod multipart_options;
mod prelude;
mod remote_s3;
mod replication;
mod replication_proxy;
mod replication_resync;
mod replication_resync_gaps;
mod replication_target_gaps;
mod replication_stats;
mod replication_targets;
mod scanner;
mod scanner_lifecycle;
mod scanner_support;
mod support;
