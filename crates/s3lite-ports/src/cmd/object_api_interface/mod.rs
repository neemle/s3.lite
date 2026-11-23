//! PORT OF go-src/cmd/object-api-interface.go (397 lines)

#![warn(unused_must_use)]

mod check_precondition_fn;
mod eval_metadata_fn;
mod eval_metadata;
mod eval_retention_bypass_fn;
mod get_object_info_fn;
mod walk_versions_sort_order;
mod constants;
mod object_options;
mod walk_options;
mod expiration_options;
mod transition_options;
mod make_bucket_options;
mod delete_bucket_options;
mod get_object_target;
mod arc_impls;
mod t_impls;

pub use check_precondition_fn::CheckPreconditionFn;
pub use eval_metadata_fn::EvalMetadataFn;
pub use eval_metadata::{eval_metadata_fn_sync, get_object};
pub use eval_retention_bypass_fn::EvalRetentionBypassFn;
pub use get_object_info_fn::GetObjectInfoFn;
pub(crate) use walk_versions_sort_order::WalkVersionsSortOrder;
pub use constants::{WALK_VERSIONS_SORT_ASC, WALK_VERSIONS_SORT_DESC};
pub use object_options::ObjectOptions;
pub use walk_options::WalkOptions;
pub use expiration_options::ExpirationOptions;
pub use transition_options::TransitionOptions;
pub use make_bucket_options::MakeBucketOptions;
pub use delete_bucket_options::DeleteBucketOptions;
pub use get_object_target::GetObjectTarget;
pub use s3lite_types::cmd::bucket_options::BucketOptions;
pub use crate::ports::object::BucketPrefix;
pub use crate::ports::object::CopyPartSpec;
pub use crate::ports::object::CopySpec;
pub use crate::ports::object::ListObjectsArgs;
pub use crate::ports::object::ListObjectsV2Args;
pub use crate::ports::object::ListUploadsArgs;
pub use crate::ports::object::ListVersionsArgs;
pub use crate::ports::object::ObjectLayer;
pub use crate::ports::object::ObjectRef;
pub use crate::ports::object::PartRef;
pub use crate::ports::object::PartsPage;
pub use crate::ports::object::ReadRequest;
pub use crate::ports::object::UploadRef;
