//! PORT OF go-src/cmd/api-datatypes.go (85 lines)
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use chrono::{DateTime, Utc, SecondsFormat};

pub use s3lite_types::reloc::usage::{DeleteMarkerMTime, DeletedObject, ObjectToDelete, ObjectV};


