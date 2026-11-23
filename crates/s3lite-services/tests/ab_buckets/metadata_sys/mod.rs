//! The bucket metadata system: reading and changing the configuration of a bucket, the order in which replicated changes
//! apply, the load at start and the refresh, and what it answers before the server is up.

mod bucket_configuration;
mod metadata_that;

use bucket_configuration::{has_config_not_found};
