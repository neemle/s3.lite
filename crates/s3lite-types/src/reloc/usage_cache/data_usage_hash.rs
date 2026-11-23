use s3lite_msgp as msgp;
use s3lite_admin_types as admin_types;
use s3lite_ctx::Ctx;
use crate::reloc::usage_cache::{admin_types, msgp};
use s3lite_bucket_rules::domain::bucket_rules::replication;
use s3lite_kernel::domain::kernel::{pathx, units};
use std::collections::{HashMap, HashSet};
use s3lite_time::Timestamp;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use tokio::sync::mpsc;
use s3lite_bucket_rules::internal::bucket::lifecycle;
use anyhow::anyhow;
use s3lite_kernel::domain::kernel::global_context::GLOBAL_CONTEXT;
use crate::prelude::Result;
use std::io::{Read, Write};

// Go stdlib errors: Is / Join
 // Go path: Clean
 // github.com/dustin/go-humanize


//msgp:clearomitted

//go:generate msgp -file $GOFILE -unexported

// dataUsageHash is the hash type used.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename = "dataUsageHash")]
pub struct DataUsageHash(pub String);

impl DataUsageHash {
// mod returns true if the hash mod cycles == cycle.
    // If cycles is 0 false is always returned.
    // If cycles is 1 true is always returned (as expected).
    // (`mod` is a Rust keyword -> mod_)
    pub fn mod_(&self, cycle: u32, cycles: u32) -> bool {
        if cycles <= 1 {
            return cycles == 1;
        }
        (xxhash_rust::xxh64::xxh64(self.0.as_bytes(), 0) as u32) % cycles == cycle % cycles
    }

// modAlt returns true if the hash mod cycles == cycle.
    // This is out of sync with mod.
    // If cycles is 0 false is always returned.
    // If cycles is 1 true is always returned (as expected).
    pub fn mod_alt(&self, cycle: u32, cycles: u32) -> bool {
        if cycles <= 1 {
            return cycles == 1;
        }
        ((xxhash_rust::xxh64::xxh64(self.0.as_bytes(), 0) >> 32) as u32) % cycles == cycle % cycles
    }
}

impl DataUsageHash {
// String returns a human readable representation of the string.
    pub fn string(&self) -> String {
        self.0.clone()
    }

// Key returns the key.
    pub fn key(&self) -> String {
        self.0.clone()
    }
}
