use crate::common::*;
use s3lite_ports::ports::storage::{FileSlice, FileSource, RenameMove, StorageAPI, StoragePath, VersionLoc};
use s3lite_testkit::catch_panic;
use s3lite_types::cmd::{DeleteOptions, FileInfo};
use s3lite_types::reloc::erasure::WalkDirOptions;
use s3lite_types::reloc::xl_consts::ReadOptions;
use std::sync::atomic::Ordering;

pub(super) const HOSTILE_BASE_NAMES: &[&str] = &[
    "",
    ".",
    "..",
    "/",
    "//",
    "../ESCAPE-MARKER",
    "a/../../ESCAPE-MARKER",
    "a/./b/../../../ESCAPE-MARKER",
    "\0",
    "a\0b",
    "bucket-a/\0/x",
    "ESCAPE-MARKER/..",
    "...",
    " ",
    "\u{202e}rtl",
    "a\\..\\..\\ESCAPE-MARKER",
    "%2e%2e/ESCAPE-MARKER",
    "\n",
    "con",
    "aux.txt",
    "-",
    "--",
    "~",
];
