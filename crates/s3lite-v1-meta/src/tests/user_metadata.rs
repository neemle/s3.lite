//! The namespace of the user metadata a read returns.
use s3lite_ports::ports::metadata::MetadataFormat;
use s3lite_types::cmd::FileInfoRequest;

use super::reading_support::{ID_B, NANOS, block, header, object_body};
use super::support::{PREFIX, container, now};
use crate::{V1MetadataFormat, V1Naming};

#[test]
fn the_user_metadata_of_every_s3_client_keeps_its_namespace() {
    let naming = V1Naming::new(PREFIX, vec!["x-amz-internal-".to_string()]).read_as(PREFIX);
    let format = V1MetadataFormat::new(naming, 10, now);
    let user = [("x-amz-meta-a", "one"), ("x-other-meta-a", "two")];
    let version = (header(3, ID_B, NANOS, 1, 0), object_body(ID_B, &[], &user));
    let record = container(&block(3, 3, &[version]), &[]);
    let request = FileInfoRequest {
        volume: "photos",
        path: "obj",
        version_id: "",
        incl_free_vers: false,
        all_parts: true,
    };
    let found = format.file_info(&record, &request, false).unwrap();
    let mut keys: Vec<&String> = found.metadata.keys().collect();
    keys.sort();
    assert_eq!(keys, ["x-amz-meta-a", "x-other-meta-a"]);
}
