use s3lite_ports::ports::layout::LayoutFormat;
use s3lite_stored_model::{LayoutError, StoredNames};
use s3lite_v1_layout::{NamingSettings, RootEntry, V1Layout};

fn directory(name: &str) -> RootEntry {
    RootEntry { name: name.to_string(), is_directory: true }
}

fn selected(vendor: &str, internal_prefix: Option<&str>, root: &[RootEntry]) -> Result<StoredNames, LayoutError> {
    let settings = NamingSettings { vendor, internal_prefix };
    V1Layout::select(&settings, &[root.to_vec()]).map(|layout| layout.names().clone())
}

#[test]
fn the_default_naming_spells_everything_with_the_product_name() {
    let names = V1Layout::default().clone().names().clone();
    assert_eq!(names.vendor, "s3lite");
    assert_eq!(names.system_directory, ".s3lite.sys");
    assert_eq!(names.internal_prefix, "x-s3lite-internal-");
    assert_eq!(names.internal_prefix_capitalised, "X-S3lite-Internal-");
    assert_eq!(names.user_prefix, "x-s3lite-meta-");
    assert_eq!(names.multipart_checksum_key, "x-s3lite-multipart-checksum");
    assert_eq!(names.multipart_checksum_type_key, "x-s3lite-multipart-checksum-type");
    assert_eq!(selected("", None, &[]), Ok(names));
    assert!(format!("{:?}", V1Layout::default()).contains(".s3lite.sys"));
}

#[test]
fn a_vendor_name_on_new_drives_renames_the_system_directory_and_the_keys() {
    let names = selected("acme1", None, &[directory("photos")]).expect("a plain vendor name");
    assert_eq!(names.system_directory, ".acme1.sys");
    assert_eq!(names.internal_prefix, "x-acme1-internal-");
    assert_eq!(names.user_prefix, "x-acme1-meta-");
    assert_eq!(names.multipart_checksum_key, "x-acme1-multipart-checksum");
}

#[test]
fn drives_that_hold_the_default_directory_keep_it_and_its_user_prefix() {
    let file = RootEntry { name: ".acme.sys".to_string(), is_directory: false };
    let names = selected("acme", None, &[directory(".s3lite.sys"), file]).expect("the drives are kept");
    assert_eq!(names.system_directory, ".s3lite.sys");
    assert_eq!(names.user_prefix, "x-s3lite-meta-");
    assert_eq!(names.multipart_checksum_key, "x-acme-multipart-checksum");
}

#[test]
fn drives_with_both_system_directories_or_a_foreign_one_are_refused() {
    let both = [directory(".s3lite.sys"), directory(".acme.sys")];
    assert_eq!(selected("acme", None, &both), Err(LayoutError::TwoSystemDirectories));
    let foreign = Err(LayoutError::ForeignSystemDirectory);
    assert_eq!(selected("", None, &[directory(".other.sys")]), foreign);
    for harmless in [".sys", "..sys", ".hidden", "other.sys"] {
        assert!(selected("", None, &[directory(harmless)]).is_ok(), "{harmless}");
    }
}

#[test]
fn a_vendor_name_is_a_short_run_of_lower_case_letters_and_digits() {
    let long = "a".repeat(33);
    for vendor in ["Acme", "ac-me", "ac me", long.as_str()] {
        assert_eq!(selected(vendor, None, &[]), Err(LayoutError::InvalidVendorName), "{vendor}");
    }
    assert!(selected(&"a".repeat(32), None, &[]).is_ok());
}

#[test]
fn the_prefix_setting_keeps_the_default_keys_on_a_renamed_server() {
    for set in ["s3lite", "x-s3lite-internal", " X-S3lite-Internal- "] {
        let names = selected("acme", Some(set), &[]).expect("a spelling of the default");
        assert_eq!(names.internal_prefix, "x-s3lite-internal-", "{set}");
        assert_eq!(names.system_directory, ".acme.sys");
    }
}

#[test]
fn the_prefix_setting_names_the_vendor_keys_only_on_a_renamed_server() {
    for set in ["upstream", "x-acme-internal-"] {
        let names = selected("acme", Some(set), &[]).expect("the vendor spelling");
        assert_eq!(names.internal_prefix, "x-acme-internal-", "{set}");
    }
    let refused = Err(LayoutError::InvalidInternalPrefix);
    assert_eq!(selected("", Some("upstream"), &[]), refused);
    assert_eq!(selected("acme", Some("x-other-internal-"), &[]), refused);
}

#[test]
fn internal_keys_are_read_by_their_vendor_name_in_any_case() {
    let default = V1Layout::default();
    assert_eq!(default.internal_name("X-S3LITE-Internal-etag"), Some("etag"));
    assert_eq!(default.internal_name("x-anyone-internal-etag"), Some("etag"));
    let renamed = V1Layout::select(&NamingSettings { vendor: "acme", internal_prefix: None }, &[]).expect("new drives");
    assert_eq!(renamed.internal_name("x-acme-internal-etag"), Some("etag"));
    assert_eq!(renamed.internal_name("x-s3lite-internal-etag"), Some("etag"));
    assert_eq!(renamed.internal_name("x-anyone-internal-etag"), None);
}

#[test]
fn user_keys_are_read_by_the_default_name_and_the_vendor_in_use() {
    let renamed = V1Layout::select(&NamingSettings { vendor: "acme", internal_prefix: None }, &[]).expect("new drives");
    assert_eq!(renamed.user_name("X-Acme-Meta-Color"), Some("Color"));
    assert_eq!(renamed.user_name("x-s3lite-meta-color"), Some("color"));
    assert_eq!(renamed.user_name("x-other-meta-color"), None);
}

#[test]
fn a_key_of_another_form_is_neither_internal_nor_user() {
    let layout = V1Layout::default();
    for key in ["", "x", "é", "x-s3lite", "x-s3lite-me", "x--meta-a", "x-a_b-meta-a", "y-s3lite-meta-a", "x-s3lite-mate-a"] {
        assert_eq!(layout.user_name(key), None, "{key}");
        assert_eq!(layout.internal_name(key), None, "{key}");
    }
}
