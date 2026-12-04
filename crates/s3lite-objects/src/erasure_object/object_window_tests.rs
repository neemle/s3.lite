//! The byte window of a read of one version: it is checked against the version before any part
//! is located, and both of its ends must fall inside the parts the version actually lists.

use crate::erasure_object::{ObjectSnapshot, ReadWindow};
use crate::object_version_revision_tests::object_info;
use crate::prelude::*;
use crate::restore_generation_tests::erasure_set;
use crate::*;
use s3lite_ports::ports::object::ObjectRef;

// A version that declares more bytes than its parts hold. Nothing upstream rejects it:
// FileInfo::is_valid checks only the erasure layout (data/parity blocks and the
// distribution), never the sum of the part sizes against the size, so a read can be
// handed exactly such a version from disk metadata.
fn version_wider_than_its_parts() -> FileInfo {
    let mut version = object_info();
    version.size = 10;
    version
}

async fn read(version: &FileInfo, window: ReadWindow) -> (Result<()>, Vec<u8>) {
    let set = erasure_set(Vec::new());
    let mut written = Vec::new();
    let result = set
        .get_object_with_file_info(
            ObjectRef::new("reports", "report.csv"),
            window,
            &mut written,
            ObjectSnapshot { file_info: version, meta_arr: Vec::new(), online_disks: Vec::new() },
        )
        .await;
    (result, written)
}

#[tokio::test]
async fn a_window_wider_than_the_object_is_refused_before_any_part_is_located() {
    let version = object_info();

    let (result, written) = read(&version, ReadWindow { start_offset: 0, length: version.size + 1 }).await;

    let Err(error) = result else {
        panic!("the object holds four bytes, so a window of five cannot be served");
    };
    let range = error.downcast_ref::<InvalidRange>().expect("an out-of-range read answers a typed range error");
    assert_eq!((range.offset_begin, range.offset_end, range.resource_size), (0, 5, 4), "the refusal names the window and the object it does not fit");
    assert!(written.is_empty(), "a refused window writes nothing");
}

#[tokio::test]
async fn a_window_starting_past_the_last_part_of_the_version_is_refused_at_its_start() {
    let version = version_wider_than_its_parts();

    let (result, written) = read(&version, ReadWindow { start_offset: 6, length: 2 }).await;

    let Err(error) = result else {
        panic!("the version lists four bytes of parts, so byte six of it is nowhere to read");
    };
    let range = error.downcast_ref::<InvalidRange>().expect("an offset no part covers answers a typed range error");
    assert_eq!((range.offset_begin, range.offset_end, range.resource_size), (6, 2, 10), "the refusal keeps the requested start and length");
    assert!(written.is_empty(), "a start no part covers writes nothing");
}

#[tokio::test]
async fn a_window_ending_past_the_last_part_of_the_version_is_refused_at_its_end() {
    let version = version_wider_than_its_parts();

    let (result, written) = read(&version, ReadWindow { start_offset: 0, length: 8 }).await;

    let Err(error) = result else {
        panic!("byte seven of a version whose parts hold four bytes cannot be located");
    };
    let range = error.downcast_ref::<InvalidRange>().expect("an end no part covers answers a typed range error");
    assert_eq!((range.offset_begin, range.offset_end, range.resource_size), (0, 8, 10), "the refusal keeps the requested window");
    assert!(written.is_empty(), "an end no part covers writes nothing");
}
