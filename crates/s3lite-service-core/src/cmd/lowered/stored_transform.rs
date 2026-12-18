//! The transformations of stored data (compression, encryption, tiering) of the current on-disk format, under the
//! naming the process uses inside: the logical internal prefix, which is the default naming of the drive layout.

use s3lite_ports::ports::layout::LayoutFormat;
use s3lite_ports::ports::transform::InternalKeys;
use s3lite_stored_model::StoredNames;
use s3lite_v1_layout::V1Layout;
use s3lite_v1_transform::V1Transform;
use std::sync::{Arc, LazyLock};

/// The internal names of a drive layout, which the transformations read the entries of a version by.
struct LayoutNames(V1Layout);

impl InternalKeys for LayoutNames {
    fn internal_name<'key>(&self, metadata_key: &'key str) -> Option<&'key str> {
        self.0.internal_name(metadata_key)
    }

    fn names(&self) -> &StoredNames {
        self.0.names()
    }
}

static TRANSFORM: LazyLock<V1Transform> = LazyLock::new(|| V1Transform::new(Arc::new(LayoutNames(V1Layout::default()))));

/// The transformations of stored data of the object metadata the process holds.
pub fn stored_transform() -> &'static V1Transform {
    &TRANSFORM
}

#[cfg(test)]
mod tests {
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
}
