//! A storage call that fails in the middle of an operation: every operation is run once for each call it makes to the object
//! layer, with that one call failing. Whatever call it is, the answer is a complete S3 reply (the operation went through, or
//! the error document names a code and the request), and what failed leaves nothing half done behind.

mod constants;
mod site;
mod bucket_failing;
mod failing_storage;
mod start;

use constants::{CORS, ENCRYPTION, HOLD, LIFECYCLE, LOCK, NOTIFICATION, PARTS, RETENTION, TAGS, UPLOADS, VERSIONING_ON};
use site::{Site};
use bucket_failing::{assert_complete, failures, prepare, site};
use start::{Start};
