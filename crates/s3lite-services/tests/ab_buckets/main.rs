//! Tests of the bucket configuration services: Object Lock state, bucket metadata and its replication ordering, the
//! bucket metadata system, lifecycle expiry and transition, and restore requests.
mod prelude;

mod lock_state;
mod config_replication;
mod lifecycle_incomplete;
mod common;
mod metadata_sys;
mod bucket_metadata_files;
mod lifecycle_expiry;
mod lifecycle_transition;
mod lock_checks;
mod restore;
