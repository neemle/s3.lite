//! Data an earlier build stored, read under the default profile: the bytes are recorded in
//! `tests/fixtures/vendor_compat_bytes/`.
#[path = "../../../../tests/vendor_fixture/mod.rs"]
mod vendor_fixture;
use s3lite_types::cmd::{FileInfo, FileInfoRequest, XlMetaV1Object, XlMetaV2};
use s3lite_types::reloc::reserved::RESERVED_METADATA_PREFIX;
use vendor_fixture::unhex;

macro_rules! recorded {
    ($file:literal) => {
        unhex(include_str!(concat!("../../../../tests/fixtures/vendor_compat_bytes/", $file)))
    };
}

fn read(buffer: &[u8]) -> FileInfo {
    let mut meta = XlMetaV2::default();
    meta.load(buffer).unwrap();
    meta.to_file_info_for(&FileInfoRequest { volume: "bucket", path: "obj", version_id: "", incl_free_vers: false, all_parts: true }).unwrap()
}

#[test]
fn versions_stored_with_either_internal_prefix_are_read() {
    for buffer in [recorded!("xlmeta_default_prefix.hex"), recorded!("xlmeta_compat_prefix.hex")] {
        let file = read(&buffer);
        assert_eq!(file.metadata.get(&format!("{RESERVED_METADATA_PREFIX}compression")).map(String::as_str), Some("klauspost/compress/s2"));
        assert_eq!((file.size, file.parts.len()), (1000, 1));
    }
}

#[test]
fn a_stored_version_of_the_first_format_loses_only_the_release_of_its_writer() {
    let mut object = XlMetaV1Object::default();
    assert!(object.unmarshal_msg(&recorded!("xlmeta_v1_object.msgp.hex")).unwrap().is_empty());
    assert_eq!((object.format.as_str(), object.stat.size, object.parts.len(), object.data_dir.as_str()), ("xl", 5, 1, "legacy"));
    assert_eq!(object.srv.release, "", "stored under the name of another profile");
    let document: XlMetaV1Object = serde_json::from_slice(&recorded!("xl_v1.json.hex")).unwrap();
    assert_eq!((document.stat.size, document.erasure.data_blocks, document.srv.release.as_str()), (5, 2, ""));
}

#[test]
fn the_first_format_names_the_section_of_its_writer_after_the_vendor() {
    let mut object = XlMetaV1Object { format: "xl".into(), ..Default::default() };
    object.srv.release = "R".into();
    let text = serde_json::to_string(&object).unwrap();
    assert!(text.contains(r#""s3lite":{"release":"R"}"#), "{text}");
    let back: XlMetaV1Object = serde_json::from_str(&text).unwrap();
    assert_eq!(back.srv.release, "R");
    let mut decoded = XlMetaV1Object::default();
    decoded.unmarshal_msg(&object.encode_msg(Vec::new())).unwrap();
    assert_eq!(decoded.srv.release, "R");
    assert!(serde_json::from_str::<XlMetaV1Object>("[1]").is_err());
    assert!(serde_json::from_str::<XlMetaV1Object>(r#"{"s3lite":1}"#).is_err());
}
