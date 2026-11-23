//! Relocation step: see `reloc/mod.rs`.

#![warn(unused_must_use)]

mod constants;
mod restore_request_type;
mod encryption;
mod metadata_entry;
mod s3_location;
mod output_location;
mod select_parameters;
mod restore_object_request;
mod parse_restore;
mod restore_obj_status;
mod lc_event_src;
mod lc_audit_event;

pub use constants::{
    LC_EVENT_SRC_DECOM, LC_EVENT_SRC_HEAL, LC_EVENT_SRC_NONE, LC_EVENT_SRC_REBAL,
    LC_EVENT_SRC_S3_COMPLETE_MULTIPART_UPLOAD, LC_EVENT_SRC_S3_COPY_OBJECT,
    LC_EVENT_SRC_S3_GET_OBJECT, LC_EVENT_SRC_S3_HEAD_OBJECT, LC_EVENT_SRC_S3_LIST_OBJECTS,
    LC_EVENT_SRC_S3_PUT_OBJECT, LC_EVENT_SRC_SCANNER, MAX_RESTORE_OBJECT_REQUEST_SIZE,
    SELECT_PARAMS_XML_NAME, SELECT_RESTORE_REQUEST, TRANSITIONED_OBJECT_NAME,
    TRANSITIONED_VERSION_ID, TRANSITION_STATUS, TRANSITION_TIER,
};
pub use restore_request_type::RestoreRequestType;
pub use encryption::Encryption;
pub use metadata_entry::MetadataEntry;
pub use s3_location::S3Location;
pub use output_location::OutputLocation;
pub use select_parameters::SelectParameters;
pub use restore_object_request::RestoreObjectRequest;
pub use parse_restore::{
    completed_restore_obj, is_restored_object_on_disk, new_lifecycle_audit_event,
    ongoing_restore_obj, parse_restore_obj_status, parse_restore_request,
};
pub use restore_obj_status::RestoreObjStatus;
pub use lc_event_src::LcEventSrc;
pub use lc_audit_event::LcAuditEvent;
