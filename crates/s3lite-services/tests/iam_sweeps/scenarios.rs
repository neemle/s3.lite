//! The scenarios the IAM sweeps run: a populated identity store, the reads of a node and the changes of the administrators.
//! Shared by the test binaries that sweep failures over the storage of IAM (`#[path]` modules, one copy of the code).
use s3lite_ctx::Ctx;
use s3lite_services::admin_types::{ACCOUNT_DISABLED, ACCOUNT_ENABLED, AccountStatus, AddOrUpdateUserReq, PolicyAssociationReq, PolicyEntitiesQuery};
use s3lite_services::cmd::*;
use s3lite_services::internal::auth;
use s3lite_services::pkg::policy;
use s3lite_time::Timestamp;
use s3lite_types::reloc::iam::{IAMUserType, MappedPolicy, UserIdentity, new_mapped_policy, get_mapped_policy_path, get_user_identity_path};
use std::sync::Arc;
use std::time::Duration;

#[path = "scenarios/scenario_fixtures.rs"]
mod scenario_fixtures;
#[path = "scenarios/store_scenarios.rs"]
mod store_scenarios;
#[path = "scenarios/directory_and_forged_scenarios.rs"]
mod directory_and_forged_scenarios;
#[allow(unused_imports)]
pub use scenario_fixtures::*;
#[allow(unused_imports)]
pub use store_scenarios::*;
#[allow(unused_imports)]
pub use directory_and_forged_scenarios::*;
