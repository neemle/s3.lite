use super::*;
use s3lite_ports::ports::transform::CompressionFormat;
use s3lite_types::reloc::reserved::{RESERVED_METADATA_PREFIX, RESERVED_METADATA_PREFIX_LOWER};

#[test]
fn the_transformations_use_the_internal_names_of_the_process() {
    let (key, value) = stored_transform().compression_entry();
    assert_eq!(key, format!("{RESERVED_METADATA_PREFIX}compression").into_bytes());
    assert_eq!(value, b"klauspost/compress/s2");
    let (key, value) = stored_transform().actual_size_entry(7);
    assert_eq!((key, value), (format!("{RESERVED_METADATA_PREFIX}actual-size").into_bytes(), b"7".to_vec()));
    let names = LayoutNames(V1Layout::default());
    assert_eq!(names.names().internal_prefix, RESERVED_METADATA_PREFIX_LOWER);
    assert_eq!(names.names().internal_prefix_capitalised, RESERVED_METADATA_PREFIX);
    assert_eq!(names.internal_name("x-s3lite-internal-actual-size"), Some("actual-size"));
    assert_eq!(names.internal_name("x-amz-meta-actual-size"), None);
}
