//! S3 client v7 data types (options, results, errors) as used by the ported code.

#![warn(unused_must_use)]

mod constants;
mod bucket_lookup_type;
mod replication_status;
mod retention_mode;
mod legal_hold_status;
mod error_response;
mod user_header;
mod url;
mod options;
mod client_options;
mod into_options;
mod advanced_get_options;
mod advanced_put_options;
mod advanced_remove_options;
mod advanced_object_tagging_options;
mod get_object_options;
mod stat_object_options;
mod put_object_options;
mod remove_object_options;
mod list_objects_options;
mod get_object_tagging_options;
mod put_object_tagging_options;
mod remove_object_tagging_options;
mod copy_src_options;
mod put_object_part_options;
mod complete_part;
mod object_part;
mod upload_info;
mod object_info;
mod bucket_info;
mod bucket_versioning_configuration;
mod common_prefix;
mod list_bucket_v2_result;

pub(crate) use constants::{
    ABS_MIN_PART_SIZE, DEFAULT_MAX_RETRY, MAX_MULTIPART_PUT_OBJECT_SIZE, MAX_PARTS_COUNT,
    MIN_PART_SIZE,
};
pub use constants::{BUCKET_LOOKUP_AUTO, BUCKET_LOOKUP_DNS, BUCKET_LOOKUP_PATH, NO_RETRIES, REPLICATION_STATUS_REPLICA};
pub use bucket_lookup_type::BucketLookupType;
pub use replication_status::ReplicationStatus;
pub use retention_mode::RetentionMode;
pub use legal_hold_status::LegalHoldStatus;
pub use error_response::ErrorResponse;
pub use user_header::{is_network_or_host_down, to_error_response};
pub(crate) use user_header::encode_user_tags;
pub use url::URL;
pub use options::Options;
pub use client_options::ClientOptions;
pub use into_options::IntoOptions;
pub use advanced_get_options::AdvancedGetOptions;
pub use advanced_put_options::AdvancedPutOptions;
pub use advanced_remove_options::AdvancedRemoveOptions;
pub use advanced_object_tagging_options::AdvancedObjectTaggingOptions;
pub use get_object_options::GetObjectOptions;
pub use stat_object_options::StatObjectOptions;
pub use put_object_options::PutObjectOptions;
pub use remove_object_options::RemoveObjectOptions;
pub use list_objects_options::ListObjectsOptions;
pub use get_object_tagging_options::GetObjectTaggingOptions;
pub use put_object_tagging_options::PutObjectTaggingOptions;
pub use remove_object_tagging_options::RemoveObjectTaggingOptions;
pub use copy_src_options::CopySrcOptions;
pub use put_object_part_options::PutObjectPartOptions;
pub use complete_part::CompletePart;
pub use object_part::ObjectPart;
pub use upload_info::UploadInfo;
pub use object_info::ObjectInfo;
pub use bucket_info::BucketInfo;
pub use bucket_versioning_configuration::BucketVersioningConfiguration;
pub use common_prefix::CommonPrefix;
pub use list_bucket_v2_result::ListBucketV2Result;
pub use crate::header::Header;

use user_header::{is_amz_header, is_srv_header, is_standard_header, is_storage_class_header, user_metadata_header};
