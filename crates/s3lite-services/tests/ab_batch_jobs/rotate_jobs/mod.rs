//! Batch key rotation: the definition, the actions a rotation needs, and runs over objects whose keys are sealed by the KMS.

mod constants;
mod kms_rotation;
mod job_its;
mod rotate_faults;
mod tail_rotate;
