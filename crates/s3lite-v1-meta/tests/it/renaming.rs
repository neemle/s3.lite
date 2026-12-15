use s3lite_ports::ports::metadata::MetadataFormat;
use s3lite_stored_model::{ObjectVersion, Version};

use super::support::{PREFIX, TIME, codec, from_hex, now, object, other_prefix, pair, sealed, wrap};
use s3lite_v1_meta::{V1MetadataFormat, V1Naming};

fn vendor() -> String {
    other_prefix()
        .trim_start_matches("x-")
        .trim_end_matches("-internal-")
        .to_string()
}

fn capitalised(name: &str) -> String {
    let mut letters = name.chars();
    letters
        .next()
        .map(|first| first.to_uppercase().chain(letters).collect())
        .unwrap_or_default()
}

fn alternate() -> V1MetadataFormat {
    V1MetadataFormat::new(V1Naming::new(other_prefix(), vec![PREFIX.to_string()]), 10, now)
}

fn any_vendor() -> V1MetadataFormat {
    V1MetadataFormat::new(V1Naming::new(PREFIX, Vec::new()).accepting_any_vendor(), 10, now)
}

type Entries = Vec<(Vec<u8>, Vec<u8>)>;

fn written(codec: &V1MetadataFormat, system: Entries, user: Entries) -> Box<ObjectVersion> {
    let mut built = object(1, TIME);
    built.system = Some(system);
    built.user = Some(user);
    let Version::Object(kept) = codec.seal(wrap(built), 0).unwrap().version else {
        panic!("object")
    };
    kept
}

#[test]
fn the_configured_write_prefix_controls_keys_and_fingerprint() {
    let default = from_hex(include_str!(
        "../../../../tests/fixtures/vendor_compat_bytes/xlmeta_default_prefix.hex"
    ));
    let compat = from_hex(include_str!(
        "../../../../tests/fixtures/vendor_compat_bytes/xlmeta_compat_prefix.hex"
    ));
    let mut journal = codec().decode(&default).unwrap();
    let stored = journal.versions[0].clone();
    journal.versions[0] = alternate().seal(stored.version, stored.writer_stamp).unwrap();
    assert_eq!(
        journal.versions[0].fingerprint,
        codec().decode(&compat).unwrap().versions[0].fingerprint
    );
    assert_eq!(alternate().encode(&journal).unwrap(), compat);
}

#[test]
fn the_case_of_the_prefix_is_kept_where_it_is_the_capitalised_form() {
    let system = vec![
        pair("X-S3lite-Internal-a", "1"),
        pair("X-S3LITE-INTERNAL-b", "2"),
        pair(&format!("{}c", other_prefix()), "3"),
    ];
    let kept = written(&alternate(), system, Vec::new());
    let expected = vec![
        pair(&format!("X-{}-Internal-a", capitalised(&vendor())), "1"),
        pair(&format!("{}b", other_prefix()), "2"),
        pair(&format!("{}c", other_prefix()), "3"),
    ];
    assert_eq!(kept.system, Some(expected));
}

#[test]
fn the_default_naming_takes_any_vendor_as_internal() {
    let user = vec![pair("x-abc9-internal-crc", "1"), pair("x-a-b-internal-crc", "2")];
    let kept = written(&any_vendor(), Vec::new(), user.clone());
    assert_eq!(kept.system, Some(vec![pair(&format!("{PREFIX}crc"), "1")]));
    assert_eq!(kept.user, Some(vec![pair("x-a-b-internal-crc", "2")]));
    assert_eq!(written(&alternate(), Vec::new(), user.clone()).user, Some(user));
}

#[test]
fn user_metadata_of_either_name_follows_the_write_spelling() {
    let user = vec![
        pair(&format!("x-{}-meta-z", vendor()), "1"),
        pair(&format!("X-{}-Meta-y", capitalised(&vendor())), "2"),
        pair("X-Amz-Meta-kept", "3"),
    ];
    let kept = written(&codec(), Vec::new(), user.clone());
    let default = vec![
        pair("x-s3lite-meta-z", "1"),
        pair("X-S3lite-Meta-y", "2"),
        pair("X-Amz-Meta-kept", "3"),
    ];
    assert_eq!(kept.user, Some(default.clone()));
    let naming = V1Naming::new(PREFIX, vec![other_prefix()]).user_metadata_written_as(format!("x-{}-meta-", vendor()));
    let moved = V1MetadataFormat::new(naming, 10, now);
    let back = written(&moved, Vec::new(), default);
    assert_eq!(back.user.unwrap()[0], user[0]);
}

#[test]
fn a_key_already_in_the_write_spelling_wins_a_collision() {
    let foreign = pair(&format!("{}k", other_prefix()), "foreign");
    let native = pair(&format!("{PREFIX}k"), "native");
    let kept = written(&codec(), vec![foreign.clone(), native.clone()], Vec::new());
    assert_eq!(kept.system, Some(vec![foreign, native]));
}

#[test]
fn the_first_key_in_byte_order_wins_among_competitors() {
    let later = pair("x-bbb-internal-k", "b");
    let system = vec![later.clone(), pair("x-aaa-internal-k", "a")];
    let kept = written(&any_vendor(), system, Vec::new());
    assert_eq!(kept.system, Some(vec![later, pair(&format!("{PREFIX}k"), "a")]));
}

#[test]
fn the_default_codec_leaves_its_own_keys_alone() {
    let system = vec![
        pair(&format!("{PREFIX}crc"), "1"),
        pair("X-S3lite-Internal-actual-size", "2"),
    ];
    let entry = sealed(wrap(ObjectVersion {
        system: Some(system.clone()),
        ..object(1, TIME)
    }));
    assert_eq!(entry.version.system(), system);
}

#[test]
fn a_prefix_without_a_name_is_not_internal() {
    let user = vec![pair("x--internal-crc", "1")];
    assert_eq!(written(&any_vendor(), Vec::new(), user.clone()).user, Some(user));
}
