use s3lite_api::cmd::*;
use s3lite_types::cmd::*;
use s3lite_erasure::cmd::*;
use s3lite_msgp as msgp;
use s3lite_time::Timestamp;
use chrono::{TimeZone, Utc};
use indexmap::IndexMap;
use std::collections::HashMap;

pub(super) const VECTORS: &str = include_str!("../fixtures/go_oracle/go_vectors.json");

pub(super) const CONTAINER_VID1: &str = "11111111-2222-3333-4444-555555555555";

pub(super) const CONTAINER_VID2: &str = "aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee";

pub(super) const CONTAINER_VID3: &str = "01234567-89ab-cdef-0123-456789abcdef";

pub(super) const CONTAINER_DD1: &str = "fedcba98-7654-3210-fedc-ba9876543210";

pub(super) const CONTAINER_DD2: &str = "0f0e0d0c-0b0a-0908-0706-050403020100";

pub(super) const HELLO: &[u8] = b"hello world";

pub(super) const ETAG1: (&str, &str) = ("etag", "5eb63bbbe01eeed093cb22bb8f5acdc3");
