use s3lite_time::Timestamp;
use anyhow::anyhow;
use crate::prelude::Result;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use crate::info::Disk;
use crate::heal::heal_scan_mode::HealScanMode;
use crate::heal::heal_item_type::HealItemType;

// HealUnknownScan default is unknown
pub const HEAL_UNKNOWN_SCAN: HealScanMode = HealScanMode(0);

// HealNormalScan checks if parts are present and not outdated
pub const HEAL_NORMAL_SCAN: HealScanMode = HealScanMode(1);

// HealDeepScan checks for parts bitrot checksums
pub const HEAL_DEEP_SCAN: HealScanMode = HealScanMode(2);

// HealItemMetadata - represents the item type for metadata heal
pub const HEAL_ITEM_METADATA: HealItemType = HealItemType(std::borrow::Cow::Borrowed("metadata"));

// HealItemBucket - represents the item type for bucket heal
pub const HEAL_ITEM_BUCKET: HealItemType = HealItemType(std::borrow::Cow::Borrowed("bucket"));

// HealItemBucketMetadata - represents the item type for bucket metadata heal
pub const HEAL_ITEM_BUCKET_METADATA: HealItemType = HealItemType(std::borrow::Cow::Borrowed("bucket-metadata"));

// HealItemObject - represents the item type for object heal
pub const HEAL_ITEM_OBJECT: HealItemType = HealItemType(std::borrow::Cow::Borrowed("object"));

// Drive state constants
pub const DRIVE_STATE_OK: &str = "ok";

pub const DRIVE_STATE_OFFLINE: &str = "offline";

pub const DRIVE_STATE_CORRUPT: &str = "corrupt";

pub const DRIVE_STATE_MISSING: &str = "missing";

pub const DRIVE_STATE_PERMISSION: &str = "permission-denied";

pub const DRIVE_STATE_FAULTY: &str = "faulty";

pub const DRIVE_STATE_ROOT_MOUNT: &str = "root-mount";

pub const DRIVE_STATE_UNKNOWN: &str = "unknown";

pub const DRIVE_STATE_UNFORMATTED: &str = "unformatted";
