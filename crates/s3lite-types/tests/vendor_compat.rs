//! The stored forms under the compatibility profile, in a process of its own: with the vendor name of the original server
//! installed, what is written is byte for byte what the build before wrote (recorded in `tests/fixtures/vendor_compat_bytes/`).
#[path = "../../../tests/vendor_fixture/mod.rs"]
mod vendor_fixture;
use s3lite_kernel::domain::kernel::metaprefix::MetaPrefix;
use s3lite_time::Timestamp;
use s3lite_types::cmd::*;
use s3lite_types::reloc::reserved::RESERVED_METADATA_PREFIX;
use std::collections::HashMap;
use vendor_fixture::{install_compat, unhex};

macro_rules! recorded {
    ($file:literal) => {
        unhex(include_str!(concat!("../../../tests/fixtures/vendor_compat_bytes/", $file)))
    };
}

fn first_format_object() -> XlMetaV1Object {
    let mut object = XlMetaV1Object { version: "1.0.2".into(), format: "xl".into(), data_dir: "legacy".into(), ..Default::default() };
    object.stat.size = 5;
    object.stat.mod_time = Timestamp::from_secs_nanos(1_600_000_000, 0);
    object.erasure.algorithm = "klauspost/reedsolomon/vandermonde".into();
    object.erasure.data_blocks = 2;
    object.erasure.parity_blocks = 2;
    object.erasure.block_size = 1_048_576;
    object.erasure.index = 1;
    object.erasure.distribution = vec![1, 2, 3, 4];
    object.srv.release = "RELEASE.2020-01-01T00-00-00Z".into();
    object.meta = Some(HashMap::from([("etag".to_string(), "abc".to_string())]));
    object.parts = vec![ObjectPartInfo { e_tag: "e".into(), number: 1, size: 5, actual_size: 5, ..Default::default() }];
    object
}

fn version() -> FileInfo {
    let mut file = new_file_info("obj", 2, 2);
    file.volume = "bucket".into();
    file.name = "obj".into();
    file.version_id = "11111111-1111-1111-1111-111111111111".into();
    file.data_dir = "22222222-2222-2222-2222-222222222222".into();
    file.size = 1000;
    file.mod_time = Timestamp::from_secs_nanos(1_700_000_000, 0);
    file.erasure.index = 1;
    // the placement of "obj" over four drives, as recorded; `new_file_info` leaves placing to its caller
    file.erasure.distribution = vec![2, 3, 4, 1];
    file.parts = vec![ObjectPartInfo { number: 1, size: 1000, actual_size: 1000, e_tag: "etag".into(), ..Default::default() }];
    file.metadata.insert("etag".into(), "0123456789abcdef".into());
    file.metadata.insert(format!("{RESERVED_METADATA_PREFIX}compression"), "klauspost/compress/s2".into());
    file
}

#[test]
fn the_first_format_is_written_and_read_as_before() {
    install_compat();
    let object = first_format_object();
    let (msgpack, json) = (recorded!("xlmeta_v1_object.msgp.hex"), recorded!("xl_v1.json.hex"));
    assert_eq!(object.encode_msg(Vec::new()), msgpack);
    assert_eq!(serde_json::to_vec(&object).unwrap(), json);
    assert_eq!(object.signature().to_vec(), recorded!("xlmeta_v1_object.signature.hex"));
    let mut read = XlMetaV1Object::default();
    read.unmarshal_msg(&msgpack).unwrap();
    assert_eq!(read.srv.release, object.srv.release);
    let read: XlMetaV1Object = serde_json::from_slice(&json).unwrap();
    assert_eq!(read.srv.release, object.srv.release);
}

#[test]
fn xl_meta_is_written_and_rewritten_as_before_under_each_internal_prefix() {
    let compat = install_compat();
    let upstream = MetaPrefix::parse("upstream").unwrap();
    assert_eq!(upstream, MetaPrefix::upstream_of(compat));
    for (prefix, recorded) in [(MetaPrefix::S3lite, recorded!("xlmeta_default_prefix.hex")), (upstream, recorded!("xlmeta_compat_prefix.hex"))] {
        let mut written = XlMetaV2::with_prefix(prefix);
        written.add_version(version()).unwrap();
        assert_eq!(written.append_to(Vec::new()).unwrap(), recorded, "{prefix:?}: a new file");
        let mut loaded = XlMetaV2::with_prefix(prefix);
        loaded.load(&recorded).unwrap();
        assert_eq!(loaded.append_to(Vec::new()).unwrap(), recorded, "{prefix:?}: read and written back");
        let file = loaded.to_file_info_for(&FileInfoRequest { volume: "bucket", path: "obj", version_id: "", incl_free_vers: false, all_parts: true }).unwrap();
        assert_eq!(file.metadata.get(&format!("{RESERVED_METADATA_PREFIX}compression")).map(String::as_str), Some("klauspost/compress/s2"));
    }
}

#[test]
fn without_a_setting_xl_meta_is_written_with_the_prefix_of_the_original() {
    install_compat();
    let mut written = XlMetaV2::default();
    written.add_version(version()).unwrap();
    assert_eq!(written.append_to(Vec::new()).unwrap(), recorded!("xlmeta_compat_prefix.hex"));
}
