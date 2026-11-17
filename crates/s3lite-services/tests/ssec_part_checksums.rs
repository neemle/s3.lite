//! SSE-C part checksums at `FileInfo::ToObjectInfo`. The multipart checksum of an SSE-C object is sealed under its object
//! key, which only the customer key opens, so the header-less `ToObjectInfo` cannot show it: the parts carry no checksum
//! and the sealed value stays on the object. They were dropped for good for a caller that holds the key;
//! `ToObjectInfoFor` is that caller's way in.
#![allow(non_snake_case)]
use s3lite_services::cmd::*;
use s3lite_types::cmd::{FileInfo, ObjectInfo, ObjectInfoTarget, ObjectPartInfo};
use s3lite_services::internal::crypto::{self, Type};
use s3lite_services::internal::hash;
use std::collections::HashMap;

const BUCKET: &str = "bkt";
const OBJECT: &str = "obj";

struct Sealed {
    fi: FileInfo,
    customerKey: Vec<u8>,
    raw: Vec<Vec<u8>>,
}

// An SSE-C multipart object of two parts whose CRC32 checksums are sealed in `FileInfo::Checksum`, as
// CompleteMultipartUpload writes them.
fn ssec_object() -> Sealed {
    let customerKey = vec![0x42u8; 32];
    let objectKey = crypto::GenerateKey(&customerKey, None);
    let sealed = objectKey.Seal(&customerKey, [9u8; 32], &crypto::SSEC.String(), BUCKET, OBJECT);
    let metadata: HashMap<String, String> = crypto::SSEC.CreateMetadata(None, &sealed);
    let raw = vec![vec![1u8, 2, 3, 4], vec![5u8, 6, 7, 8]];
    let combined: Vec<u8> = raw.concat();
    let typ = hash::ChecksumCRC32 | hash::ChecksumMultipart | hash::ChecksumIncludesMultipart;
    let blob = hash::NewChecksumFromData(typ, &combined).expect("checksum").AppendTo(Vec::new(), Some(&combined));
    let mut fi = FileInfo { Metadata: metadata, ..Default::default() };
    for n in 1..=2 {
        fi.Parts.push(ObjectPartInfo { Number: n, Size: 10, ActualSize: 10, ..Default::default() });
    }
    fi.Checksum = Some(metadataEncrypter(objectKey)("object-checksum", &blob));
    Sealed { fi, customerKey, raw }
}

fn part_crc(oi: &ObjectInfo, i: usize) -> Option<String> {
    oi.Parts[i].Checksums.as_ref().and_then(|m| m.get("CRC32")).cloned()
}

#[test]
fn the_header_less_conversion_keeps_the_checksum_sealed_for_the_request_path() {
    let app = AppState::new();
    let s = ssec_object();
    let oi = s.fi.ToObjectInfo(&app.cfg, BUCKET, OBJECT, false);
    assert_eq!(part_crc(&oi, 0), None, "no customer key: nothing to show");
    assert_eq!(part_crc(&oi, 1), None);
    assert_eq!(oi.Checksum, s.fi.Checksum.clone().unwrap(), "the sealed checksum stays on the object");
}

fn target<'a>(app: &'a AppState, ssecKey: &'a [u8]) -> ObjectInfoTarget<'a> {
    ObjectInfoTarget { dec: &app.cfg, bucket: BUCKET, object: OBJECT, versioned: false, ssecKey }
}

#[test]
fn a_caller_with_the_customer_key_gets_the_part_checksums() {
    let app = AppState::new();
    let s = ssec_object();
    let oi = s.fi.ToObjectInfoFor(&target(&app, &s.customerKey));
    let b64 = |b: &[u8]| base64::Engine::encode(&base64::engine::general_purpose::STANDARD, b);
    assert_eq!(part_crc(&oi, 0), Some(b64(&s.raw[0])));
    assert_eq!(part_crc(&oi, 1), Some(b64(&s.raw[1])));
}

#[test]
fn a_wrong_customer_key_shows_nothing_and_does_not_panic() {
    let app = AppState::new();
    let s = ssec_object();
    let oi = s.fi.ToObjectInfoFor(&target(&app, &[0x13u8; 32]));
    assert_eq!(part_crc(&oi, 0), None);
}
