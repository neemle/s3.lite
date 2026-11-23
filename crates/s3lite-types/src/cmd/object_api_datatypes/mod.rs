//! PORT OF go-src/cmd/object-api-datatypes.go (682 lines)

#![warn(unused_must_use)]

mod backend_type;
mod constants;
mod storage_info;
mod bucket_info;
mod object_info;
mod replicate_object_info;
mod multipart_info;
mod list_parts_info;
mod list_multiparts_info;
mod transitioned_object;
mod deleted_object_info;
mod list_object_versions_info;
mod list_objects_info;
mod list_objects_v2_info;
mod part_info;
mod complete_part;
mod complete_multipart_upload;
mod new_multipart_upload_result;
mod get_object_attributes_response;
mod zero_i64;
mod object_attributes_checksum;
mod object_attributes_parts;
mod object_attributes_part;

pub use backend_type::BackendType;
pub use constants::UNKNOWN;
pub use storage_info::StorageInfo;
pub use bucket_info::BucketInfo;
pub use object_info::ObjectInfo;
pub use replicate_object_info::ReplicateObjectInfo;
pub use multipart_info::MultipartInfo;
pub use list_parts_info::ListPartsInfo;
pub use list_multiparts_info::ListMultipartsInfo;
pub use transitioned_object::TransitionedObject;
pub use deleted_object_info::DeletedObjectInfo;
pub use list_object_versions_info::ListObjectVersionsInfo;
pub use list_objects_info::ListObjectsInfo;
pub use list_objects_v2_info::ListObjectsV2Info;
pub use part_info::PartInfo;
pub use complete_part::CompletePart;
pub use complete_multipart_upload::CompleteMultipartUpload;
pub use new_multipart_upload_result::NewMultipartUploadResult;
pub use get_object_attributes_response::GetObjectAttributesResponse;
pub use object_attributes_checksum::ObjectAttributesChecksum;
pub use object_attributes_parts::ObjectAttributesParts;
pub use object_attributes_part::ObjectAttributesPart;
pub use crate::reloc::usage_cache::DATA_USAGE_BUCKET_LEN;
pub use crate::reloc::usage_cache::DATA_USAGE_BUCKET_LEN_V1;
pub use crate::reloc::usage_cache::DATA_USAGE_VERSION_LEN;
pub use crate::reloc::usage_cache::ObjectHistogramInterval;
pub use crate::reloc::usage_cache::OBJECTS_HISTOGRAM_INTERVALS;
pub use crate::reloc::usage_cache::OBJECTS_HISTOGRAM_INTERVALS_V1;
pub use crate::reloc::usage_cache::OBJECTS_VERSION_COUNT_INTERVALS;

use zero_i64::{is_zero_i64};
