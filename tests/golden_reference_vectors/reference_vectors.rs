use s3lite_erasure::cmd::*;
use crate::vectors_info::vec_bytes;

/// format.json as written by the reference (encoding/json of formatErasureV3).
#[test]
fn reference_vectors_format_json() {
    crate::compat::install_compat();
    let reference = vec_bytes("format_erasure_json");
    let f: FormatErasureV3 = serde_json::from_slice(&reference).unwrap();
    assert_eq!(f.erasure.sets[0].len(), 4);
    let back = serde_json::to_vec(&f).unwrap();
    assert_eq!(String::from_utf8_lossy(&back), String::from_utf8_lossy(&reference), "format.json must re-serialise identically");
}
