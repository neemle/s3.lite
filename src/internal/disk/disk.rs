//! PORT OF go-src/internal/disk/disk.go (62 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)]
use super::*;
use crate::prelude::*;

// Info stat fs struct is container which holds following values
// Total - total size of the volume / disk
// Free - free size of the volume / disk
// Files - total inodes available
// Ffree - free inodes available
// FSType - file system type
// Major - major dev id
// Minor - minor dev id
// Devname - device name
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Info {
    pub Total: u64,
    pub Free: u64,
    pub Used: u64,
    pub Files: u64,
    pub Ffree: u64,
    pub FSType: String,
    pub Major: u32,
    pub Minor: u32,
    pub Name: String,
    pub Rotational: Option<bool>,
    pub NRRequests: u64,
}

// IOStats contains stats of a single drive
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct IOStats {
    pub ReadIOs: u64,
    pub ReadMerges: u64,
    pub ReadSectors: u64,
    pub ReadTicks: u64,
    pub WriteIOs: u64,
    pub WriteMerges: u64,
    pub WriteSectors: u64,
    pub WriteTicks: u64,
    pub CurrentIOs: u64,
    pub TotalTicks: u64,
    pub ReqTicks: u64,
    pub DiscardIOs: u64,
    pub DiscardMerges: u64,
    pub DiscardSectors: u64,
    pub DiscardTicks: u64,
    pub FlushIOs: u64,
    pub FlushTicks: u64,
}
