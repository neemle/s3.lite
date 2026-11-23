//! SSE-C part checksums at `FileInfo::ToObjectInfo`. The multipart checksum of an SSE-C object is sealed under its object
//! key, which only the customer key opens, so the header-less `ToObjectInfo` cannot show it: the parts carry no checksum
//! and the sealed value stays on the object; the request path fills them with the client's key.
use s3lite_ports::ports::locking::NetLocker;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_service_core::cmd::{AppState, HostDecrypter, metadata_encrypter};
use s3lite_types::cmd::HTTPRangeSpecMethods;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_types::cmd::{FileInfo, ObjectInfo, ObjectPartInfo};
use s3lite_services::internal::crypto::{self, Type};
use s3lite_services::internal::hash;
use std::collections::HashMap;

const BUCKET: &str = "bkt";
const OBJECT: &str = "obj";

// An SSE-C multipart object of two parts whose CRC32 checksums are sealed in `FileInfo::Checksum`, as
// CompleteMultipartUpload writes them.
fn ssec_object() -> FileInfo {
    let customer_key = vec![0x42u8; 32];
    let object_key = crypto::generate_key(&customer_key, None);
    let sealed = object_key.seal(&customer_key, [9u8; 32], &crypto::SSEC.string(), crypto::ObjectPath { bucket: BUCKET, object: OBJECT });
    let metadata: HashMap<String, String> = crypto::SSEC.create_metadata(None, &sealed);
    let combined: Vec<u8> = [[1u8, 2, 3, 4], [5u8, 6, 7, 8]].concat();
    let typ = hash::CHECKSUM_CRC32 | hash::CHECKSUM_MULTIPART | hash::CHECKSUM_INCLUDES_MULTIPART;
    let blob = hash::new_checksum_from_data(typ, &combined).expect("checksum").append_to(Vec::new(), Some(&combined));
    let mut file_info = FileInfo { metadata: metadata, ..Default::default() };
    for n in 1..=2 {
        file_info.parts.push(ObjectPartInfo { number: n, size: 10, actual_size: 10, ..Default::default() });
    }
    file_info.checksum = Some(metadata_encrypter(object_key)("object-checksum", &blob));
    file_info
}

fn part_crc(oi: &ObjectInfo, i: usize) -> Option<String> {
    oi.parts[i].checksums.as_ref().and_then(|part| part.get("CRC32")).cloned()
}

#[test]
fn the_header_less_conversion_keeps_the_checksum_sealed_for_the_request_path() {
    let app = AppState::new();
    let file_info = ssec_object();
    let object_info = file_info.to_object_info(&HostDecrypter(app.host_ports()), BUCKET, OBJECT, false);
    assert_eq!(part_crc(&object_info, 0), None, "no customer key: nothing to show");
    assert_eq!(part_crc(&object_info, 1), None);
    assert_eq!(object_info.checksum, file_info.checksum.clone().unwrap(), "the sealed checksum stays on the object");
}
