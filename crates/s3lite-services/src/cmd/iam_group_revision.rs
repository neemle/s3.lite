//! PORT OF go-src/cmd/iam-group-revision.go (164 lines)
#![warn(unused_must_use)]
use s3lite_time::Timestamp;
use super::*;
use crate::prelude::*;
use crate::s3_client::pkg::set;
use s3lite_ctx::Ctx;

#[derive(Default, Clone)]
pub(crate) struct IamGroupMutation {
    pub members: Vec<String>,
    pub remove: bool,
    pub status_only: bool,
}

// Merge the intended mutation with the record read under the distributed
// revision lock, not the older cache used to prepare the request.
pub(crate) fn merge_iam_group_mutation(ctx: &Ctx, previous: &GroupInfo, next: &mut GroupInfo) {
    let op = match ctx.value::<IamGroupMutation>() {
        Some(op) if !(previous.deleted || previous.version == 0) => op,
        _ => return,
    };
    let mut members = set::create_string_set(&previous.members);
    let mut grants: HashMap<String, Timestamp> = previous.member_grants.clone(); // maps.Clone (nil stays empty)
    if op.status_only {
        // Only the status changes.
    } else if op.remove {
        for member in op.members.iter() {
            members.remove_entries(member);
            grants.remove(member);
        }
        next.status = previous.status.clone();
    } else {
        let requested = set::create_string_set(&next.members);
        for member in op.members.iter() {
            if !requested.includes(member) {
                continue;
            }
            let at = next.member_grants.get(member).cloned().unwrap_or_default();
            if at.is_before(&grants.get(member).cloned().unwrap_or_default()) {
                continue;
            }
            members.add_entry(member);
            grants.insert(member.clone(), at);
        }
        next.status = previous.status.clone();
    }
    next.members = members.to_slice();
    next.member_grants = grants;
    next.members.sort();
}

// A non-nil map is supplied by the versioned peer envelope, including for
// snapshots. Missing times are unknown, never the snapshot's newer timestamp.
pub(crate) fn with_iam_group_grants(ctx: &Ctx, grants: HashMap<String, Timestamp>) -> Ctx {
    ctx.with_value(IamGroupGrants(grants))
}
pub use s3lite_ports::cmd::iam_cache::IamGroupGrants;
