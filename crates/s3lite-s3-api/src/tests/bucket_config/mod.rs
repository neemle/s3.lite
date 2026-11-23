//! The bucket sub-resources: versioning, tagging, policy, lifecycle, CORS, object lock, encryption, notification,
//! replication and the fixed answers (ACL, website, accelerate, payer, logging, location).

mod constants;
mod bucket_stored;
mod configuration_document;

use constants::{VERSIONING_OFF, VERSIONING_ON};
use bucket_stored::{bucket};
