//! Items lowered out of `cmd/iam_group_revision` so that the crates form a DAG (services split, phase A).

use s3lite_types::reloc::iam::GroupInfo;
use std::collections::HashMap;
use s3lite_time::Timestamp;
use s3lite_s3client::pkg::set;
use s3lite_ctx::Ctx;

#[derive(Default, Clone)]
pub struct IamGroupMutation {
    pub members: Vec<String>,
    pub remove: bool,
    pub status_only: bool,
}

impl IamGroupMutation {
    // The mutation removes its members from the previous membership.
    pub fn remove_from(&self, members: &mut set::StringSet, grants: &mut HashMap<String, Timestamp>) {
        for member in &self.members {
            members.remove_entries(member);
            grants.remove(member);
        }
    }

    // The mutation adds its members, unless the previous record granted them later.
    pub fn add_requested(&self, requested_group: &GroupInfo, members: &mut set::StringSet, grants: &mut HashMap<String, Timestamp>) {
        for member in &self.members {
            let granted_at = requested_group.member_grants.get(member).cloned().unwrap_or_default();
            if granted_at.is_before(&grants.get(member).cloned().unwrap_or_default()) {
                continue;
            }
            members.add_entry(member);
            grants.insert(member.clone(), granted_at);
        }
    }
}

// Merge the intended mutation with the record read under the distributed
// revision lock, not the older cache used to prepare the request.
pub fn merge_iam_group_mutation(ctx: &Ctx, previous: &GroupInfo, next: &mut GroupInfo) {
    let mutation = match ctx.value::<IamGroupMutation>() {
        Some(mutation) if !(previous.deleted || previous.version == 0) => mutation,
        _ => return,
    };
    let mut members = set::create_string_set(&previous.members);
    let mut grants: HashMap<String, Timestamp> = previous.member_grants.clone(); // maps.Clone (nil stays empty)
    if mutation.status_only {
        // Only the status changes.
    } else {
        if mutation.remove {
            mutation.remove_from(&mut members, &mut grants);
        } else {
            mutation.add_requested(next, &mut members, &mut grants);
        }
        next.status = previous.status.clone();
    }
    next.members = members.to_slice();
    next.member_grants = grants;
    next.members.sort();
}
