//! PORT OF go-src/cmd/iam-group-revision.go (164 lines)
#![warn(unused_must_use)]
use std::collections::HashMap;
use s3lite_time::Timestamp;
use s3lite_s3client::pkg::set;
use s3lite_ctx::Ctx;




// A non-nil map is supplied by the versioned peer envelope, including for
// snapshots. Missing times are unknown, never the snapshot's newer timestamp.
pub fn with_iam_group_grants(ctx: &Ctx, grants: HashMap<String, Timestamp>) -> Ctx {
    ctx.with_value(IamGroupGrants(grants))
}
pub use s3lite_ports::cmd::iam_cache::IamGroupGrants;
