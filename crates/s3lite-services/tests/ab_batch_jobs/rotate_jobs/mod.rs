//! Batch key rotation: the definition, the actions a rotation needs, and runs over objects whose keys are sealed by the KMS.

mod constants;
mod kms_rotation;
mod job_its;

use constants::{KEY_ID};
use kms_rotation::{install_kms, job_of, put_encrypted, rotation, run, sealed_metadata, stored_metadata};
