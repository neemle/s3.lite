//! PORT OF go-src/cmd/batch-expire.go (1003 lines)

#![warn(unused_must_use)]

mod batch_job_expire_purge;
mod batch_job_expire_filter;
mod parse_tag;
mod constants;
mod batch_job_expire;
mod expire_obj_info;
mod expire_authorizer;
mod batch_counts;
mod purged_counts;
mod purge_step;
mod expire_launch;
mod expire_run;
mod expire_run_walk_execute;
mod walk_end;
mod expire_batcher;
mod batch_expire_job_error;

pub use batch_job_expire_purge::BatchJobExpirePurge;
pub use batch_job_expire_filter::BatchJobExpireFilter;
pub use parse_tag::{batch_load_and_authorize, is_err_object_locked, parse_tag_map};
pub(crate) use constants::{
    BATCH_EXPIRE_FORMAT, BATCH_EXPIRE_NAME, BATCH_EXPIRE_VERSION,
    BATCH_EXPIRE_VERSION_V1,
};
pub use constants::MAX_BATCH_RULES;
pub use batch_job_expire::BatchJobExpire;
pub use expire_obj_info::ExpireObjInfo;
pub use purged_counts::PurgedCounts;
pub use batch_expire_job_error::BatchExpireJobError;
pub use crate::batch_job_info::*;

