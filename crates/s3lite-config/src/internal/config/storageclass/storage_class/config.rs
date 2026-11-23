use anyhow::anyhow;
use crate::prelude::{Error, Result};
use serde::{Deserialize, Serialize};
use crate::internal::config;
use std::sync::LazyLock;
use crate::pkg::env;
use crate::internal::config::storageclass::storage_class::constants::{KI_BYTE, RRS};
use crate::internal::config::storageclass::storage_class::storage_class::StorageClass;

// Config storage class configuration
#[derive(Clone, Default, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    #[serde(rename = "standard")]
    pub standard: StorageClass,
    #[serde(rename = "rrs")]
    pub rrs: StorageClass,
    #[serde(rename = "optimize")]
    pub optimize: String,
    #[serde(skip)]
    pub(super) inline_block: i64,

    #[serde(skip)]
    pub(super) initialized: bool,
}

impl Config {
// GetParityForSC - Returns the data and parity drive count based on storage class
    // If storage class is set using the env vars S3LITE_STORAGE_CLASS_RRS and
    // S3LITE_STORAGE_CLASS_STANDARD or server config fields corresponding values are
    // returned.
    //
    // -- if input storage class is empty then standard is assumed
    //
    // -- if input is RRS but RRS is not configured/initialized '-1' parity
    //
    //	for RRS is assumed, the caller is expected to choose the right parity
    //	at that point.
    //
    // -- if input is STANDARD but STANDARD is not configured/initialized '-1' parity
    //
    //	is returned, the caller is expected to choose the right parity
    //	at that point.
    pub fn get_parity_for_sc(&self, sc: &str) -> i32 {
        if !self.initialized {
            return -1;
        }
        if sc.trim() == RRS { self.rrs.parity } else { self.standard.parity }
    }

// ShouldInline returns true if the shardSize is worthy of inline
    // if versioned is true then we chosen 1/8th inline block size
    // to satisfy the same constraints.
    pub fn should_inline(&self, shard_size: i64, versioned: bool) -> bool {
        if shard_size < 0 {
            return false;
        }

        let mut inline_block: i64;
        {
            inline_block = (128 * KI_BYTE) as i64;
            if self.initialized {
                inline_block = self.inline_block;
            }
        }

        if versioned {
            return shard_size <= inline_block / 8;
        }
        shard_size <= inline_block
    }

// InlineBlock indicates the size of the block which will be used to inline
    // an erasure shard and written along with xl.meta on the drive, on a versioned
    // bucket this value is automatically chosen to 1/8th of the this value, make
    // sure to put this into consideration when choosing this value.
    pub fn inline_block(&self) -> i64 {
        if !self.initialized {
            return (128 * KI_BYTE) as i64;
        }
        self.inline_block
    }

// AvailabilityOptimized - returns true if the storage-class is availability
    // optimized, meaning we will use additional parities when drives are offline
    // to retain parity SLA.
    //
    // Default is "availability" optimized.
    pub fn availability_optimized(&self) -> bool {
        if !self.initialized {
            return true;
        }
        self.optimize == "availability" || self.optimize == ""
    }

// Update update storage-class with new config
    pub fn update(&mut self, new_cfg: Config) {
        self.rrs = new_cfg.rrs;
        self.standard = new_cfg.standard;
        self.optimize = new_cfg.optimize;
        self.inline_block = new_cfg.inline_block;
        self.initialized = true;
    }
}
