use s3lite_api::cmd::*;
use s3lite_types::cmd::*;
use s3lite_erasure::cmd::*;
use s3lite_msgp as msgp;
use s3lite_time::Timestamp;
use chrono::{TimeZone, Utc};
use indexmap::IndexMap;
use std::collections::HashMap;
use crate::vectors_info::vec_bytes;

/// format.json as written by Go (encoding/json of formatErasureV3).
#[test]
fn go_vectors_format_json() {
    let go = vec_bytes("format_erasure_json");
    let f: FormatErasureV3 = serde_json::from_slice(&go).unwrap();
    assert_eq!(f.erasure.sets[0].len(), 4);
    let back = serde_json::to_vec(&f).unwrap();
    assert_eq!(String::from_utf8_lossy(&back), String::from_utf8_lossy(&go), "format.json must re-serialise identically");
}
