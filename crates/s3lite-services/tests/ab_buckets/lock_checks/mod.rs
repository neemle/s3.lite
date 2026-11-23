//! The Object Lock of buckets and writes: what a bucket configures, what a write may carry, what protects a stored version
//! against deletion and overwrite, and who may change a retention.

mod constants;
mod locked_retention;
mod may_version;
mod lookup;
mod case;

use constants::{FUTURE, PAST, RETENTION, VERSION};
use locked_retention::{head, locked_server, lookup, not_found, retention_info, stored_with};
use lookup::{Lookup};
use case::{Case};
