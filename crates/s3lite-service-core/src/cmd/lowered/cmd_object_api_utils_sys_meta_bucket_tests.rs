use super::*;
use md5::{Digest, Md5};

#[test]
fn bucket_names_follow_dns_label_rules_and_allow_the_system_volume() {
    let sys = SysDirs::standard();
    assert!(is_valid_bucket_or_sys_name(&sys, sys.meta()));
    for bucket in ["records", "logs-07.eu2", "2026.11", "123.example"] {
        assert!(is_valid_bucket_or_sys_name(&sys, bucket), "{bucket}");
    }
    for bucket in [
        "bk",
        "archive..local",
        "-records",
        "logs.eu-",
        "Records",
        "logs_archive",
        "records{backup",
        "records#backup",
        "logs:2026",
        "192.0.2.10",
    ] {
        assert!(!is_valid_bucket_or_sys_name(&sys, bucket), "{bucket}");
    }
    assert!(is_valid_bucket_name(&"b".repeat(63)));
    assert!(!is_valid_bucket_name(&"b".repeat(64)));
}

#[test]
fn an_object_name_limit_is_measured_in_utf8_bytes() {
    let name = "é".repeat(512);
    check_object_name_for_length_and_slash("records", &name).unwrap();
    let error = check_object_name_for_length_and_slash("records", &(name + "a")).unwrap_err();
    let error = error.downcast_ref::<ObjectNameTooLong>().unwrap();
    assert_eq!(error.bucket, "records");
    assert_eq!(error.object.len(), 1025);
    let error = check_object_name_for_length_and_slash("records", "/logs/today").unwrap_err();
    let error = error.downcast_ref::<ObjectNamePrefixAsSlash>().unwrap();
    assert_eq!(error.object, "/logs/today");
}

#[test]
fn completion_hashes_parts_in_order_with_support_for_opaque_etags() {
    let first = Md5::digest(b"part one");
    let last = Md5::digest(b"part three");
    let tags = [
        format!("\"{}\"", hex::encode(&first[..])),
        String::from("opaque-part-tag"),
        hex::encode(&last[..]),
    ];
    let parts = tags
        .into_iter()
        .enumerate()
        .map(|(index, e_tag)| CompletePart {
            part_number: (index + 1) as i32,
            e_tag,
            ..Default::default()
        })
        .collect::<Vec<_>>();
    let mut md5 = Md5::new();
    md5.update(first);
    md5.update(b"opaque-part-tag");
    md5.update(last);
    assert_eq!(get_complete_multipart_md5(&parts), format!("{}-3", hex::encode(&md5.finalize()[..])));
}
