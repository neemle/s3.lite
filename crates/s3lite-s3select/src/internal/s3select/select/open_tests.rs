use std::io::Write;
use std::sync::atomic::Ordering;

use flate2::{Compression, write::GzEncoder};
use serde_json::json;

use super::*;
use crate::internal::s3select::input_reader_tests::{input, next};
use crate::internal::s3select::{as_select_error, csv, json as json_records};

mod open_scan_ranges;
mod open_compression;
use open_scan_ranges::{request};
