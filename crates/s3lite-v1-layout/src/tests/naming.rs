//! Node 1, parts 2 and 3, and the root node's table of fixed values.

use super::spelled;
use super::support::{layout, select, settings};
use crate::{NamingSettings, RootEntry, V1Layout};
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
    let format = layout(spelled("{v}"));
    let names = format.names();
    assert_eq!(names.system_directory, spelled(".{v}.sys"));
    assert_eq!(names.internal_prefix, spelled("x-{v}-internal-"));
    assert_eq!(names.internal_prefix_capitalised, spelled("X-{V}-Internal-"));
    assert_eq!(names.user_prefix, spelled("x-{v}-meta-"));
    assert_eq!(names.multipart_checksum_key, spelled("x-{v}-multipart-checksum"));
    assert_eq!(names.multipart_checksum_type_key, spelled("x-{v}-multipart-checksum-type"));
}

#[test]
fn a_vendor_name_is_lower_case_letters_and_digits_of_at_most_32_bytes() {
    let longest = "a1234567890123456789012345678901";
    assert_eq!(longest.len(), 32);
    assert_eq!(layout(longest).names().system_directory, format!(".{longest}.sys"));
    let longer = "a12345678901234567890123456789012";
    for refused in [
        longer, spelled("{V}"), "min io", "min-io", "min.io", "min_io", "../x", "x/y", "é",
    ] {
        let chosen = NamingSettings {
            vendor: refused,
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
    let chosen = settings(spelled("{v}"));
    let fresh = select(&chosen, &[&["bucket"], &[]]).unwrap();
    assert_eq!(fresh.names().system_directory, spelled(".{v}.sys"));
    let own = select(&chosen, &[&[spelled(".{v}.sys")], &[]]).unwrap();
    assert_eq!(own.names().system_directory, spelled(".{v}.sys"));
    let taken = select(&chosen, &[&[], &[".s3lite.sys", "bucket"]]).unwrap();
    assert_eq!(taken.names().system_directory, ".s3lite.sys");
    // the internal prefix follows the vendor name, the user prefix the directory
    assert_eq!(taken.names().user_prefix, "x-s3lite-meta-");
    assert_eq!(own.names().user_prefix, spelled("x-{v}-meta-"));
    assert_eq!(taken.names().internal_prefix, spelled("x-{v}-internal-"));
}

#[test]
fn both_system_directories_refuse_the_start() {
    let chosen = settings(spelled("{v}"));
    for found in [
        &[&[spelled(".{v}.sys"), ".s3lite.sys"] as &[&str]] as &[&[&str]],
        &[&[spelled(".{v}.sys")], &[".s3lite.sys"]],
    ] {
        assert_eq!(select(&chosen, found).err(), Some(LayoutError::TwoSystemDirectories));
    }
}

#[test]
fn a_system_directory_of_another_product_refuses_the_drive() {
    for (vendor, foreign) in [("", spelled(".{v}.sys")), ("", ".acme.sys"), (spelled("{v}"), ".acme.sys")] {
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

fn prefix(vendor: &'static str, value: &'static str) -> Result<String, LayoutError> {
    let chosen = NamingSettings {
        vendor,
        internal_prefix: Some(value),
    };
    select(&chosen, &[]).map(|found| found.names().internal_prefix.clone())
}

#[test]
fn the_internal_prefix_may_be_set_to_the_default_one_in_either_naming() {
    for vendor in ["", spelled("{v}")] {
        for value in ["s3lite", "x-s3lite-internal-"] {
            assert_eq!(prefix(vendor, value).unwrap(), "x-s3lite-internal-");
        }
    }
}

#[test]
fn only_the_alternate_naming_may_set_the_alternate_prefix() {
    for value in ["upstream", spelled("x-{v}-internal-"), spelled("x-{v}-internal--"), "upstream--"] {
        assert_eq!(prefix(spelled("{v}"), value).unwrap(), spelled("x-{v}-internal-"), "{value}");
        assert_eq!(prefix("", value).err(), Some(LayoutError::InvalidInternalPrefix));
    }
    for value in ["upstream", "x-acme-internal-"] {
        assert_eq!(prefix("acme", value).unwrap(), "x-acme-internal-");
    }
    assert_eq!(
        prefix("acme", spelled("x-{v}-internal-")).err(),
        Some(LayoutError::InvalidInternalPrefix)
    );
    for value in ["", spelled("{v}"), "x-acme-internal-", spelled("x-{v}"), "upstream-x"] {
        let refused = prefix(spelled("{v}"), value).err();
        assert_eq!(refused, Some(LayoutError::InvalidInternalPrefix), "{value}");
    }
}

#[test]
fn a_set_prefix_is_written_in_both_letter_cases() {
    let chosen = NamingSettings {
        vendor: spelled("{v}"),
        internal_prefix: Some("s3lite"),
    };
    let found = select(&chosen, &[]).unwrap();
    assert_eq!(found.names().internal_prefix_capitalised, "X-S3lite-Internal-");
    assert_eq!(found.names().user_prefix, spelled("x-{v}-meta-"));
}

#[test]
fn an_internal_key_is_read_in_any_letter_case() {
    for vendor in ["", spelled("{v}")] {
        let format = layout(vendor);
        for key in [
            "x-s3lite-internal-Compression",
            "X-S3lite-Internal-Compression",
            spelled("x-{v}-internal-Compression"),
            spelled("X-{U}-INTERNAL-Compression"),
            spelled("x-{V}-Internal-Compression"),
        ] {
            assert_eq!(format.internal_name(key), Some("Compression"), "{vendor} {key}");
        }
    }
}

#[test]
fn the_default_naming_counts_every_name_as_internal() {
    let format = layout("");
    for key in ["x-acme-internal-crc", "X-A1-Internal-crc"] {
        assert_eq!(format.internal_name(key), Some("crc"), "{key}");
    }
}

#[test]
fn the_alternate_naming_counts_the_default_name_and_its_own() {
    let format = layout("acme");
    assert_eq!(format.internal_name("x-acme-internal-inline-data"), Some("inline-data"));
    assert_eq!(format.internal_name("X-Acme-Internal-inline-data"), Some("inline-data"));
    assert_eq!(format.internal_name("x-s3lite-internal-crc"), Some("crc"));
    assert_eq!(format.internal_name(spelled("x-{v}-internal-crc")), None);
    assert_eq!(layout(spelled("{v}")).internal_name("x-acme-internal-crc"), None);
}

#[test]
fn a_key_without_the_internal_form_is_not_internal() {
    let format = layout("");
    for key in [
        spelled("x-{v}-meta-crc"),
        spelled(" x-{v}-internal-crc"),
        spelled("x-{v}-internal"),
        "x--internal-crc",
        "x-mi_nio-internal-crc",
        "x-mi-nio-internal-crc",
        spelled("y-{v}-internal-crc"),
        spelled("x-{v}"),
        "content-type",
        "é",
        "xé",
        "",
    ] {
        assert_eq!(format.internal_name(key), None, "{key}");
    }
}

#[test]
fn a_user_key_is_read_for_the_default_name_and_its_own_only() {
    for vendor in ["", spelled("{v}")] {
        let format = layout(vendor);
        assert_eq!(format.user_name("x-s3lite-meta-color"), Some("color"), "{vendor}");
        assert_eq!(format.user_name("X-S3lite-Meta-color"), Some("color"), "{vendor}");
        assert_eq!(format.user_name("x-acme-meta-color"), None, "{vendor}");
        assert_eq!(format.user_name("x-s3lite-internal-color"), None, "{vendor}");
    }
    assert_eq!(layout(spelled("{v}")).user_name(spelled("X-{U}-META-color")), Some("color"));
    assert_eq!(layout("").user_name(spelled("x-{v}-meta-color")), None);
}

#[test]
fn a_prefix_setting_is_read_trimmed_in_any_letter_case_and_without_its_last_dash() {
    for value in [
        " X-S3LITE-InTeRnAl ",
        "x-s3lite-internal",
        "S3Lite",
        "\tx-s3lite-internal-\n",
    ] {
        assert_eq!(prefix(spelled("{v}"), value).unwrap(), "x-s3lite-internal-", "{value:?}");
    }
    for value in ["UpStream", spelled(" X-{V}-Internal ")] {
        assert_eq!(prefix(spelled("{v}"), value).unwrap(), spelled("x-{v}-internal-"), "{value:?}");
    }
}

#[test]
fn only_directories_at_a_drive_root_are_system_directories() {
    let file = |name: &str| RootEntry {
        name: name.to_string(),
        is_directory: false,
    };
    let root = vec![file(spelled(".{v}.sys")), file(".acme.sys"), file(".s3lite.sys")];
    let kept = V1Layout::select(&settings(spelled("{v}")), &[root]).unwrap();
    assert_eq!(kept.names().system_directory, spelled(".{v}.sys"));
}
