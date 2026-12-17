//! The user metadata a read returns, under every compatibility profile: the keys follow the rewriting of the server
//! (`x-amz-meta-*` is no metadata of any vendor, the spellings of the profile and of the product are read as the product's).
use super::metadata_hostile_bodies::{Entry, map, number, text, uuid};
use super::metadata_port::{DIR_A, block, framed, object_record, open};
use super::*;
use crate::cmd::xl_storage::metadata_format::naming;
use s3lite_kernel::domain::kernel::metaprefix::MetaPrefix;
use s3lite_kernel::domain::kernel::vendor::Vendor;
use s3lite_ports::ports::metadata::MetadataFormat;
use s3lite_types::cmd::{FileInfoRequest, XL_V1_SECTION_MSGP};
use s3lite_v1_meta::V1MetadataFormat;

const KEYS: [&str; 6] = [
    "x-amz-meta-a",
    "X-Amz-Meta-A",
    "x-s3lite-meta-a",
    "X-S3lite-Meta-A",
    "x-minio-meta-a",
    "x-other-meta-a",
];

fn record(drive: &XlStorage, key: &str) -> Vec<u8> {
    let user = map(&[(key, text("value"))]);
    let held: Vec<Entry<'_>> = vec![("ID", uuid(VERSION_B)), ("DDir", uuid(DIR_A)), ("MetaUsr", user)];
    let body = map(&[("Type", number(1)), ("V2Obj", map(&held)), ("v", number(1_710_000_000))]);
    framed(3, &block(3, &[(object_record(drive, |_| {}).0, body)]), &[])
}

fn reading(profile: MetaPrefix) -> V1MetadataFormat {
    let naming = naming(MetaPrefix::S3lite, profile)
        .read_as(MetaPrefix::S3lite.lower())
        .legacy_section_named(XL_V1_SECTION_MSGP.get());
    V1MetadataFormat::new(naming, 10, || 0)
}

#[tokio::test]
async fn user_metadata_keys_are_read_as_the_server_rewrites_them_under_every_profile() {
    let (drive, _dir) = open("vendors").await;
    let request = FileInfoRequest {
        volume: "photos",
        path: "obj",
        version_id: "",
        incl_free_vers: false,
        all_parts: true,
    };
    for name in ["s3lite", "amz", "minio", "acme"] {
        let vendor = Vendor::new(name).unwrap();
        let format = reading(MetaPrefix::upstream_of(&vendor));
        for key in KEYS {
            let expected = MetaPrefix::S3lite.to_stored_in(&vendor, key).into_owned();
            let info = format.file_info(&record(&drive, key), &request, false).unwrap();
            let keys: Vec<&String> = info.metadata.keys().collect();
            assert_eq!(keys, [&expected], "profile {name}, key {key}");
        }
    }
}
