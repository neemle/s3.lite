//! PORT OF go-src/cmd/iam-group-revision.go (164 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use s3lite_time::Timestamp;
use super::*;
use crate::prelude::*;
use crate::s3_client::pkg::set;
use s3lite_ctx::Ctx;
use crate::vendor::time;

#[derive(Default, Clone)]
pub struct iamGroupMutation {
    pub Members: Vec<String>,
    pub Remove: bool,
    pub StatusOnly: bool,
}

// Merge the intended mutation with the record read under the distributed
// revision lock, not the older cache used to prepare the request.
pub fn mergeIAMGroupMutation(ctx: &Ctx, previous: &GroupInfo, next: &mut GroupInfo) {
    let op = match ctx.value::<iamGroupMutation>() {
        Some(op) if !(previous.Deleted || previous.Version == 0) => op,
        _ => return,
    };
    let mut members = set::CreateStringSet(&previous.Members);
    let mut grants: HashMap<String, Timestamp> = previous.MemberGrants.clone(); // maps.Clone (nil stays empty)
    if op.StatusOnly {
        // Only the status changes.
    } else if op.Remove {
        for member in op.Members.iter() {
            members.Remove(member);
            grants.remove(member);
        }
        next.Status = previous.Status.clone();
    } else {
        let requested = set::CreateStringSet(&next.Members);
        for member in op.Members.iter() {
            if !requested.Contains(member) {
                continue;
            }
            let at = next.MemberGrants.get(member).cloned().unwrap_or_default();
            if at.is_before(&grants.get(member).cloned().unwrap_or_default()) {
                continue;
            }
            members.Add(member);
            grants.insert(member.clone(), at);
        }
        next.Status = previous.Status.clone();
    }
    next.Members = members.ToSlice();
    next.MemberGrants = grants;
    next.Members.sort();
}

// A non-nil map is supplied by the versioned peer envelope, including for
// snapshots. Missing times are unknown, never the snapshot's newer timestamp.
pub fn withIAMGroupGrants(ctx: &Ctx, grants: HashMap<String, Timestamp>) -> Ctx {
    return ctx.with_value(iamGroupGrants(grants));
}
pub use s3lite_ports::cmd::iam_cache::iamGroupGrants;
