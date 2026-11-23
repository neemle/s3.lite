//! PORT OF go-src/cmd/iam-group-revision.go (164 lines)
#![warn(unused_must_use)]
use s3lite_time::Timestamp;
use s3lite_ports::ports::tier::WarmBackend;
use s3lite_service_core::cmd::BucketMetadataRegistry;
use s3lite_service_core::cmd::hub_ports::{PoolDecommissionControl, TierConfigEditing};
use s3lite_types::reloc::iam::GroupInfo;
use base64::Engine as _;
use crate::ReaderPtr as _;
use crate::ReqInfoPtr as _;
use crate::Store as _;
use crate::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_erasure::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::Store as _;
use s3lite_erasure::prelude::Type as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_ports::prelude::Type as _;
use s3lite_rpc_client::prelude::ReqInfoPtr as _;
use s3lite_service_core::cmd::Type as _;
use s3lite_service_core::internal::logger::ReqInfoPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::Store as _;
use s3lite_service_core::prelude::Type as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_types::prelude::Type as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;
use s3lite_xl_storage::prelude::Type as _;
use std::collections::HashMap;
use crate::s3_client::pkg::set;
use s3lite_ctx::Ctx;

#[derive(Default, Clone)]
pub struct IamGroupMutation {
    pub members: Vec<String>,
    pub remove: bool,
    pub status_only: bool,
}

impl IamGroupMutation {
    // The mutation removes its members from the previous membership.
    fn remove_from(&self, members: &mut set::StringSet, grants: &mut HashMap<String, Timestamp>) {
        for member in &self.members {
            members.remove_entries(member);
            grants.remove(member);
        }
    }

    // The mutation adds its members, unless the previous record granted them later.
    fn add_requested(&self, requested_group: &GroupInfo, members: &mut set::StringSet, grants: &mut HashMap<String, Timestamp>) {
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

// A non-nil map is supplied by the versioned peer envelope, including for
// snapshots. Missing times are unknown, never the snapshot's newer timestamp.
pub fn with_iam_group_grants(ctx: &Ctx, grants: HashMap<String, Timestamp>) -> Ctx {
    ctx.with_value(IamGroupGrants(grants))
}
pub use s3lite_ports::cmd::iam_cache::IamGroupGrants;
