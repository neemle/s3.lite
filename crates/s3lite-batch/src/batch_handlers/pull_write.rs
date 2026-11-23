use std::collections::HashMap;
use crate::batch_handlers::copied_lock::CopiedLock;

// The version a pull writes to the destination key, and what it copies along.
pub struct PullWrite<'a> {
    pub bucket: &'a str,
    pub object: &'a str,
    pub version_id: &'a str,
    // The pull keeps the version ID of the source.
    pub keeps_version: bool,
    pub user_defined: &'a HashMap<String, String>,
    pub copied_lock: CopiedLock,
}
