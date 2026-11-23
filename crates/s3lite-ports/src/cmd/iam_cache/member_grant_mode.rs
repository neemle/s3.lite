use s3lite_time::Timestamp;
use s3lite_kernel::domain::kernel::miscutil::utc_now;
use s3lite_types::domain::types::typed_errors::{IamError, RequestError};
use s3lite_types::reloc::iam::{
    GroupInfo, IAMUserType, IamRevision, IamRevisionIndex, LDAP_USERS_SYS_TYPE, MappedPolicy,
    MappedPolicyMap, PolicyDoc, REG_USER, SRV_USERS_SYS_TYPE, STATUS_DISABLED, STS_USER,
    UserIdentity, UsersSysType, get_group_info_path, get_mapped_policy_path,
};
use crate::prelude::{Error, Result};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;
use crate::s3_client::pkg::set;
use s3lite_ctx::Ctx;
use s3lite_auth::jwt;
use crate::ports::iam::MappedPolicyKey;

// memberGrantMode - how the members of a group record are granted: by an edit of the group, or by the replication of
// a record of `origin` (`grants` are the member grants of a versioned record).
pub(super) struct MemberGrantMode {
    pub(super) origin: Timestamp,
    pub(super) replicated: bool,
    pub(super) grants: Option<HashMap<String, Timestamp>>,
}
