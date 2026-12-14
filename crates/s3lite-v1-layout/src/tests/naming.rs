//! Node 1, parts 2 and 3, and the root node's table of fixed values.

use super::support::{layout, select, settings};
use crate::{NamingSettings, V1Layout};
use s3lite_ports::ports::layout::LayoutFormat;
use s3lite_stored_model::LayoutError;

#[test]
fn the_default_naming_writes_the_values_of_the_fixed_table() {
    for chosen in ["", "s3lite"] {
        let format = layout(chosen);
        let names = format.names();
        assert_eq!(names.vendor, "s3lite");
        assert_eq!(names.system_directory, ".s3lite.sys");
        assert_eq!(names.internal_prefix, "x-s3lite-internal-");
        assert_eq!(names.internal_prefix_capitalised, "X-S3lite-Internal-");
        assert_eq!(names.user_prefix, "x-s3lite-meta-");
        assert_eq!(names.multipart_checksum_key, "x-s3lite-multipart-checksum");
        assert_eq!(names.multipart_checksum_type_key, "x-s3lite-multipart-checksum-type");
    }
    assert_eq!(V1Layout::default().names(), layout("").names());
}

#[test]
fn the_alternate_naming_writes_the_values_of_the_fixed_table() {
    let format = layout("minio");
    let names = format.names();
    assert_eq!(names.system_directory, ".minio.sys");
    assert_eq!(names.internal_prefix, "x-minio-internal-");
    assert_eq!(names.internal_prefix_capitalised, "X-Minio-Internal-");
    assert_eq!(names.user_prefix, "x-minio-meta-");
    assert_eq!(names.multipart_checksum_key, "x-minio-multipart-checksum");
    assert_eq!(names.multipart_checksum_type_key, "x-minio-multipart-checksum-type");
}

#[test]
fn a_vendor_name_is_lower_case_letters_and_digits_of_at_most_32_bytes() {
    let longest = "a1234567890123456789012345678901";
    assert_eq!(longest.len(), 32);
    assert_eq!(layout(longest).names().system_directory, format!(".{longest}.sys"));
    let longer = "a12345678901234567890123456789012";
    for refused in [
        longer, "Minio", "min io", "min-io", "min.io", "min_io", "../x", "x/y", "é",
    ] {
        let chosen = NamingSettings {
            vendor: refused,
            system_directory: None,
            internal_prefix: None,
        };
        assert_eq!(
            select(&chosen, &[]).err(),
            Some(LayoutError::InvalidVendorName),
            "{refused}"
        );
    }
}

#[test]
fn another_vendor_keeps_the_default_system_directory_where_the_drives_already_have_it() {
    let chosen = settings("minio");
    let fresh = select(&chosen, &[&["bucket"], &[]]).unwrap();
    assert_eq!(fresh.names().system_directory, ".minio.sys");
    let own = select(&chosen, &[&[".minio.sys"], &[]]).unwrap();
    assert_eq!(own.names().system_directory, ".minio.sys");
    let taken = select(&chosen, &[&[], &[".s3lite.sys", "bucket"]]).unwrap();
    assert_eq!(taken.names().system_directory, ".s3lite.sys");
    // the prefix follows the vendor name, not the directory
    assert_eq!(taken.names().internal_prefix, "x-minio-internal-");
}

#[test]
fn both_system_directories_refuse_the_start() {
    let chosen = settings("minio");
    for found in [
        &[&[".minio.sys", ".s3lite.sys"] as &[&str]] as &[&[&str]],
        &[&[".minio.sys"], &[".s3lite.sys"]],
    ] {
        assert_eq!(select(&chosen, found).err(), Some(LayoutError::TwoSystemDirectories));
    }
}

#[test]
fn a_system_directory_of_another_product_refuses_the_drive() {
    for (vendor, foreign) in [("", ".minio.sys"), ("", ".acme.sys"), ("minio", ".acme.sys")] {
        let refused = select(&settings(vendor), &[&["bucket"], &[foreign]]);
        assert_eq!(
            refused.err(),
            Some(LayoutError::ForeignSystemDirectory),
            "{vendor} {foreign}"
        );
    }
    let kept = select(
        &settings(""),
        &[&[".sys", "a.sys", ".sys.bak", "..sysx", ".Trash-1000", ".s3lite.sys"]],
    );
    assert_eq!(kept.unwrap().names().system_directory, ".s3lite.sys");
}

fn custom(name: &'static str, found: &[&[&str]]) -> Result<V1Layout, LayoutError> {
    let chosen = NamingSettings {
        vendor: "",
        system_directory: Some(name),
        internal_prefix: None,
    };
    select(&chosen, found)
}

#[test]
fn a_custom_system_directory_is_used_as_named() {
    for name in [".store", ".my_store-1.v2", ".Data", ".x.sys"] {
        assert_eq!(custom(name, &[&["bucket"]]).unwrap().names().system_directory, name);
    }
    let longest = ".a12345678901234567890123456789012345678901234567890123456789012";
    assert_eq!(longest.len(), 64);
    assert!(custom(longest, &[]).is_ok());
}

#[test]
fn a_custom_system_directory_name_must_keep_to_its_grammar() {
    let longer = ".a123456789012345678901234567890123456789012345678901234567890123";
    for name in ["", "store", ".", "..", ".store.", ".a/b", ".a b", ".é", longer] {
        assert_eq!(
            custom(name, &[]).err(),
            Some(LayoutError::InvalidSystemDirectory),
            "{name}"
        );
    }
}

#[test]
fn a_custom_system_directory_leaves_no_other_one_beside_it() {
    for found in [".s3lite.sys", ".minio.sys"] {
        let refused = custom(".store", &[&[found]]);
        assert_eq!(refused.err(), Some(LayoutError::ForeignSystemDirectory), "{found}");
    }
}

fn prefix(vendor: &'static str, value: &'static str) -> Result<String, LayoutError> {
    let chosen = NamingSettings {
        vendor,
        system_directory: None,
        internal_prefix: Some(value),
    };
    select(&chosen, &[]).map(|found| found.names().internal_prefix.clone())
}

#[test]
fn the_internal_prefix_may_be_set_to_the_default_one_in_either_naming() {
    for vendor in ["", "minio"] {
        for value in ["s3lite", "x-s3lite-internal-"] {
            assert_eq!(prefix(vendor, value).unwrap(), "x-s3lite-internal-");
        }
    }
}

#[test]
fn only_the_alternate_naming_may_set_the_alternate_prefix() {
    for value in ["upstream", "x-minio-internal-"] {
        assert_eq!(prefix("minio", value).unwrap(), "x-minio-internal-");
        assert_eq!(prefix("acme", value).unwrap(), "x-minio-internal-");
        assert_eq!(prefix("", value).err(), Some(LayoutError::InvalidInternalPrefix));
    }
    for value in [
        "",
        "minio",
        "X-Minio-Internal-",
        "x-acme-internal-",
        "x-s3lite-internal",
    ] {
        let refused = prefix("minio", value).err();
        assert_eq!(refused, Some(LayoutError::InvalidInternalPrefix), "{value}");
    }
}

#[test]
fn a_set_prefix_is_written_in_both_letter_cases() {
    let chosen = NamingSettings {
        vendor: "minio",
        system_directory: None,
        internal_prefix: Some("s3lite"),
    };
    let found = select(&chosen, &[]).unwrap();
    assert_eq!(found.names().internal_prefix_capitalised, "X-S3lite-Internal-");
    assert_eq!(found.names().user_prefix, "x-minio-meta-");
}

#[test]
fn a_reader_takes_both_spellings_of_the_prefix_in_either_letter_case() {
    for vendor in ["", "minio"] {
        let format = layout(vendor);
        for key in [
            "x-s3lite-internal-compression",
            "X-S3lite-Internal-compression",
            "x-minio-internal-compression",
            "X-Minio-Internal-compression",
        ] {
            assert_eq!(format.internal_name(key), Some("compression"), "{vendor} {key}");
        }
    }
}

#[test]
fn a_reader_takes_the_prefix_of_its_own_vendor() {
    let format = layout("acme");
    assert_eq!(format.internal_name("x-acme-internal-inline-data"), Some("inline-data"));
    assert_eq!(format.internal_name("X-Acme-Internal-inline-data"), Some("inline-data"));
    assert_eq!(format.internal_name("x-s3lite-internal-crc"), Some("crc"));
    assert_eq!(layout("").internal_name("x-acme-internal-crc"), None);
}

#[test]
fn no_other_spelling_is_an_internal_key() {
    let format = layout("minio");
    for key in [
        "X-MINIO-INTERNAL-crc",
        "x-Minio-internal-crc",
        "x-minio-meta-crc",
        " x-minio-internal-crc",
        "x-minio-internal",
        "content-type",
        "",
    ] {
        assert_eq!(format.internal_name(key), None, "{key}");
    }
}
