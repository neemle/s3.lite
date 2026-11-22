//! s3lite-services (rank R7): facade of the service layer.
//!
//! The code lives in `s3lite-service-core` and in the crates that were split out of it (spec "Services split map"); this crate
//! keeps the old paths (`s3lite_services::cmd::*`, `internal`, `pkg`, `domain`, ...) alive for the inbound crates, the root binary and the
//! integration tests. It holds no logic.
#![warn(unused_must_use)]

pub use s3lite_service_core::*;

pub mod first_start;

pub mod cmd {
    pub use s3lite_service_core::cmd::*;
    pub use s3lite_api_vocabulary::*;
    pub use s3lite_scanner::*;
    pub use s3lite_event_notification::*;
    pub use s3lite_object_support::*;
    pub use s3lite_tier::*;
    pub use s3lite_namespace_locks::*;
    pub use s3lite_scanner::*;
    pub use s3lite_scanner::*;
    pub use s3lite_scanner::*;
    pub use s3lite_storage_host::*;
    pub use s3lite_erasure_sets::*;
    pub use s3lite_request_auth::*;
    pub use s3lite_bucket_meta::*;
    pub use s3lite_erasure_set::*;
    pub use s3lite_site_repl::*;
    pub use s3lite_metrics_types::*;
    pub use s3lite_metrics::*;
    pub use s3lite_server_config::*;
    pub use s3lite_cluster::*;
}
