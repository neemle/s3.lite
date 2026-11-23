//! PORT OF go-src/cmd/bucket-lifecycle.go (1197 lines)

#![warn(unused_must_use)]

mod expiry_transition;
mod restore_object_request_impls;

pub use expiry_transition::{
    enqueue_transition_immediate, init_background_expiry, new_expiry_state,
    new_lifecycle_sys_over, new_transition_state, post_restore_opts, validate_transition_tier,
};
pub use s3lite_types::reloc::ilm::TRANSITION_STATUS;
pub use s3lite_types::reloc::ilm::TRANSITIONED_OBJECT_NAME;
pub use s3lite_types::reloc::ilm::TRANSITIONED_VERSION_ID;
pub use s3lite_types::reloc::ilm::TRANSITION_TIER;
pub use s3lite_types::reloc::ilm::RestoreRequestType;
pub use s3lite_types::reloc::ilm::SELECT_RESTORE_REQUEST;
pub use s3lite_types::reloc::ilm::Encryption;
pub use s3lite_types::reloc::ilm::MetadataEntry;
pub use s3lite_types::reloc::ilm::S3Location;
pub use s3lite_types::reloc::ilm::OutputLocation;
pub use s3lite_types::reloc::ilm::SelectParameters;
pub use s3lite_types::reloc::ilm::SELECT_PARAMS_XML_NAME;
pub use s3lite_types::reloc::ilm::RestoreObjectRequest;
pub use s3lite_types::reloc::ilm::MAX_RESTORE_OBJECT_REQUEST_SIZE;
pub use s3lite_types::reloc::ilm::parse_restore_request;
pub use s3lite_types::reloc::ilm::RestoreObjStatus;
pub use s3lite_types::reloc::ilm::ongoing_restore_obj;
pub use s3lite_types::reloc::ilm::completed_restore_obj;
pub use s3lite_types::reloc::ilm::parse_restore_obj_status;
pub use s3lite_types::reloc::ilm::is_restored_object_on_disk;
