//! The tests of the replication, IAM and site replication services that used to sit in the pool crate beside its fixture (they need services
//! that crate cannot build): they run on the services test bed.
#![allow(dead_code, unused_imports)]

mod fixture {
    pub use s3lite_testkit::services_server::{ROOT_ACCESS_KEY, TestServer, reader_of as put_reader};
}
mod data_usage_load;
mod iam_revision_replay;
mod iam_revision_save;
mod iam_sys_gaps;
mod repl_bed;
mod repl_deletes;
mod repl_destinations;
mod repl_mrf_resync;
mod repl_multipart;
mod replica_options;
mod site_sys;
mod user_providers;
mod api_config_pool;
mod batch_rotate;
