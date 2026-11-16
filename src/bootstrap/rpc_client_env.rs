//! Facade: moved to the crate `s3lite-services` (W5), which owns every process-wide static the environment reads.
pub use s3lite_services::envs::rpc_client_env::*;
