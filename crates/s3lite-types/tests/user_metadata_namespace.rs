//! The user metadata keys at the xl.meta boundary on a volume of an older server (the process runs with its vendor name): they are
//! stored in the spelling of the volume whatever the setting of the internal prefix, read back in the product's, never
//! swallow each other's value, and keep a non-ASCII value and the case of the rest of the key.
use s3lite_kernel::domain::kernel::metaprefix::MetaPrefix;
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use s3lite_kernel::domain::kernel::vendor::{self, Vendor};
use s3lite_time::Timestamp;
use s3lite_types::cmd::{FileInfo, FileInfoRequest, ObjectPartInfo, XlMetaV2, new_file_info};

const NON_ASCII: &str = "Zürich \u{1F680} ñandú";

/// The process of these tests runs with the vendor name `older`; the prefix of its volume.
fn older() -> MetaPrefix {
    vendor::install(Vendor::new("older").unwrap()).unwrap();
    MetaPrefix::upstream_of(vendor::active())
}

fn contains(buffer: &[u8], needle: &str) -> bool {
    buffer.windows(needle.len()).any(|window| window == needle.as_bytes())
}

/// One version with the given user metadata, stored under `prefix`.
fn stored(prefix: MetaPrefix, vid: &str, user: &[(&str, &str)]) -> Vec<u8> {
    let mut file_info = new_file_info("obj", 2, 2);
    file_info.volume = "bucket".to_string();
    file_info.name = "obj".to_string();
    file_info.version_id = vid.to_string();
    file_info.data_dir = uuid::Uuid::new_v4().to_string();
    file_info.size = 10;
    file_info.mod_time = Timestamp::from_secs_nanos(1_700_000_000, 0);
    file_info.erasure.index = 1;
    file_info.parts = vec![ObjectPartInfo { number: 1, size: 10, actual_size: 10, e_tag: "etag".into(), ..Default::default() }];
    for (key, value) in user {
        file_info.metadata.insert((*key).to_string(), (*value).to_string());
    }
    let mut x = XlMetaV2::with_prefix(prefix);
    x.add_version(file_info).unwrap();
    x.append_to(Vec::new()).unwrap()
}

fn read(buffer: &[u8], vid: &str) -> FileInfo {
    let mut x = XlMetaV2::default();
    x.load(buffer).unwrap();
    x.to_file_info_for(&FileInfoRequest { volume: "bucket", path: "obj", version_id: vid, incl_free_vers: false, all_parts: true }).unwrap()
}

#[test]
fn user_metadata_is_stored_in_the_spelling_of_the_volume_and_read_in_the_one_of_the_product() {
    let (prefix, vid) = (older(), uuid::Uuid::new_v4().to_string());
    let buffer = stored(prefix, &vid, &[("x-s3lite-meta-city", NON_ASCII), ("X-S3lite-Meta-Land", "x"), ("x-amz-meta-plain", "unchanged")]);
    // what the original server reads as user metadata
    assert!(contains(&buffer, "x-older-meta-city") && contains(&buffer, "X-Older-Meta-Land") && contains(&buffer, "x-amz-meta-plain"));
    assert!(!contains(&buffer, "s3lite-meta") && !contains(&buffer, "S3lite-Meta"));
    let got = read(&buffer, &vid);
    assert_eq!(got.metadata.get("x-s3lite-meta-city").map(String::as_str), Some(NON_ASCII));
    assert_eq!(got.metadata.get("X-S3lite-Meta-Land").map(String::as_str), Some("x"));
    assert_eq!(got.metadata.get("x-amz-meta-plain").map(String::as_str), Some("unchanged"));
    assert!(!got.metadata.keys().any(|key| key.to_ascii_lowercase().contains("older")));
}

#[test]
fn the_stored_versions_keep_the_spelling_on_the_volume_while_the_logical_ones_do_not() {
    let (prefix, vid) = (older(), uuid::Uuid::new_v4().to_string());
    let buffer = stored(prefix, &vid, &[("x-s3lite-meta-city", "c")]);
    let mut x = XlMetaV2::default();
    x.load(&buffer).unwrap();
    let versions = x.stored_versions().unwrap();
    assert_eq!(versions.iter().map(|(id, _)| id.as_str()).collect::<Vec<_>>(), [vid.as_str()]);
    let object = versions[0].1.object_v2.as_ref().unwrap();
    assert!(object.meta_user.contains_key("x-older-meta-city") && !object.meta_user.contains_key("x-s3lite-meta-city"));
    assert!(object.meta_sys.keys().all(|key| !key.to_ascii_lowercase().starts_with("x-s3lite-internal-")), "{:?}", object.meta_sys.keys().collect::<Vec<_>>());
    let (_, logical) = x.find_version_str(&vid).unwrap();
    assert!(logical.object_v2.unwrap().meta_user.contains_key("x-s3lite-meta-city"));
}

#[test]
fn the_setting_of_the_internal_prefix_does_not_move_the_user_keys() {
    let (prefix, vid) = (older(), uuid::Uuid::new_v4().to_string());
    let MetaPrefix::Upstream(spelling) = prefix else { panic!("an upstream prefix") };
    // `S3LITE_INTERNAL_META_PREFIX=s3lite` on the volume of the older server
    let internal_own = MetaPrefix::Split { internal: None, user: Some(spelling) };
    assert_eq!(MetaPrefix::S3lite.on_volume(&SysDirs::for_vendor(vendor::active())), internal_own);
    let buffer = stored(internal_own, &vid, &[("x-s3lite-meta-city", NON_ASCII)]);
    assert!(contains(&buffer, "x-older-meta-city") && !contains(&buffer, "x-s3lite-meta-city"));
    assert_eq!(read(&buffer, &vid).metadata.get("x-s3lite-meta-city").map(String::as_str), Some(NON_ASCII));
}

#[test]
fn on_the_native_volume_of_a_profile_that_fell_back_to_it_the_user_keys_are_the_products() {
    let (prefix, vid) = (older(), uuid::Uuid::new_v4().to_string());
    // the setting is unset: the internal keys follow the profile, the user keys the volume
    let on_native = prefix.on_volume(&SysDirs::for_vendor(&Vendor::default()));
    assert!(on_native.is_upstream());
    let buffer = stored(on_native, &vid, &[("x-s3lite-meta-city", NON_ASCII)]);
    assert!(contains(&buffer, "x-s3lite-meta-city") && !contains(&buffer, "x-older-meta-city"));
    assert_eq!(read(&buffer, &vid).metadata.get("x-s3lite-meta-city").map(String::as_str), Some(NON_ASCII));
}

#[test]
fn two_keys_for_one_name_are_both_kept_and_neither_value_is_lost() {
    let (prefix, vid) = (older(), uuid::Uuid::new_v4().to_string());
    // the written keys: the older server's own and the product's, beside each other
    let buffer = stored(prefix, &vid, &[("x-older-meta-a", "older"), ("x-s3lite-meta-a", "product"), ("X-Older-Meta-a", "canonical")]);
    let values: Vec<(String, String)> = {
        let mut values: Vec<_> = read(&buffer, &vid).metadata.into_iter().filter(|(key, _)| key.to_ascii_lowercase().contains("-meta-a")).collect();
        values.sort();
        values
    };
    let seen: Vec<&str> = values.iter().map(|(_, value)| value.as_str()).collect();
    assert_eq!(seen.len(), 3, "every value is read back: {values:?}");
    for value in ["older", "product", "canonical"] {
        assert!(seen.contains(&value), "{value} was lost: {values:?}");
    }
    // the key that already has the name keeps it; of the others the smallest takes the free names
    assert!(values.contains(&("x-s3lite-meta-a".to_string(), "product".to_string())));
    assert!(values.contains(&("X-S3lite-Meta-a".to_string(), "canonical".to_string())));
    assert!(values.contains(&("x-older-meta-a".to_string(), "older".to_string())));
}

#[test]
fn the_letter_case_of_the_prefix_is_free_and_the_rest_of_the_key_is_kept() {
    let (prefix, vid) = (older(), uuid::Uuid::new_v4().to_string());
    let buffer = stored(prefix, &vid, &[("x-S3LITE-META-MiXed-ñ", "1"), ("X-s3lite-meta-Ünï", "2")]);
    assert!(contains(&buffer, "x-older-meta-MiXed-ñ") && contains(&buffer, "X-Older-Meta-Ünï"));
    let got = read(&buffer, &vid);
    assert_eq!(got.metadata.get("x-s3lite-meta-MiXed-ñ").map(String::as_str), Some("1"));
    assert_eq!(got.metadata.get("X-S3lite-Meta-Ünï").map(String::as_str), Some("2"));
}

#[test]
fn the_spelling_of_a_name_that_is_not_the_server_s_is_left_as_it_is() {
    let (prefix, vid) = (older(), uuid::Uuid::new_v4().to_string());
    let buffer = stored(prefix, &vid, &[("x-other-meta-a", "kept")]);
    assert!(contains(&buffer, "x-other-meta-a"));
    assert_eq!(read(&buffer, &vid).metadata.get("x-other-meta-a").map(String::as_str), Some("kept"));
}
