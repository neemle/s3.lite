use s3lite_stored_model::{DeleteMarker, Version, VersionFlags, VersionId};

use super::support::{TIME, internal, object, other_prefix, pair, sealed, wrap};

const LATER: &str = "Fri, 01 Jan 2100 00:00:00 GMT";
const EARLIER: &str = "Sat, 01 Jan 2000 00:00:00 GMT";

fn flags_of(system: Vec<(Vec<u8>, Vec<u8>)>, restore: Option<&str>) -> VersionFlags {
    let mut built = object(1, TIME);
    built.system = Some(system);
    built.user = restore.map(|value| vec![pair("x-amz-restore", value)]);
    sealed(wrap(built)).flags
}

fn gone(restore: &str) -> bool {
    !flags_of(vec![internal("transition-status", "complete")], Some(restore)).data_on_drive
}

#[test]
fn flags_mirror_the_metadata() {
    let plain = flags_of(Vec::new(), None);
    assert!(plain.data_on_drive && !plain.inline_data && !plain.free_version);
    let other = (
        format!("{}inline-data", other_prefix().to_uppercase()).into_bytes(),
        b"true".to_vec(),
    );
    assert!(flags_of(vec![other], None).inline_data);
    assert!(!flags_of(vec![internal("transition-status", "complete")], None).data_on_drive);
    assert!(flags_of(vec![internal("transition-status", "pending")], None).data_on_drive);
}

#[test]
fn a_restored_copy_counts_while_it_has_not_expired() {
    assert!(!gone(&format!("ongoing-request=\"false\", expiry-date=\"{LATER}\"")));
    assert!(!gone(&format!("ongoing-request=false, expiry-date=\"{LATER}\"")));
}

#[test]
fn any_other_restore_value_counts_as_no_copy() {
    assert!(gone(&format!("ongoing-request=\"false\", expiry-date=\"{EARLIER}\"")));
    assert!(gone(&format!("ongoing-request=\"true\", expiry-date=\"{LATER}\"")));
    assert!(gone("ongoing-request=\"true\""));
    assert!(gone("ongoing-request=\"false\""));
    assert!(gone("ongoing-request=\"false\", expiry-date=\"soon\""));
    assert!(gone("nonsense"));
}

#[test]
fn only_a_marker_is_a_free_version_and_only_an_object_has_data_flags() {
    assert!(!flags_of(vec![internal("free-version", "")], None).free_version);
    let system = Some(vec![internal("free-version", ""), internal("inline-data", "true")]);
    let marker = DeleteMarker {
        id: VersionId([1; 16]),
        modified_ns: TIME,
        system,
    };
    let flags = sealed(Version::DeleteMarker(marker)).flags;
    assert_eq!(
        flags,
        VersionFlags {
            free_version: true,
            ..VersionFlags::default()
        }
    );
}

#[test]
fn a_restore_value_that_is_not_text_counts_as_no_copy() {
    let mut built = object(1, TIME);
    built.system = Some(vec![internal("transition-status", "complete")]);
    built.user = Some(vec![(b"x-amz-restore".to_vec(), vec![0xff])]);
    assert!(!sealed(wrap(built)).flags.data_on_drive);
}

#[test]
fn the_space_after_the_comma_of_a_restore_value_is_optional() {
    assert!(!gone(&format!("ongoing-request=\"false\",expiry-date=\"{LATER}\"")));
}

#[test]
fn the_names_of_a_restore_value_are_trimmed_and_the_day_may_be_unpadded() {
    assert!(!gone(
        "ongoing-request=false, expiry-date=Fri,  1 Jan 2100 00:00:00 GMT"
    ));
    assert!(!gone(&format!(
        " ongoing-request =\"false\",  expiry-date =\"{LATER}\""
    )));
    assert!(!gone("ongoing-request=false, expiry-date=Fri, 1 Jan 2100 00:00:00 GMT"));
    assert!(!gone(&format!("ongoing-request=false, expiry-date=\"\"{LATER}")));
}

#[test]
fn a_restore_value_off_its_grammar_is_no_copy() {
    for value in [
        format!("ongoing-request=\"false\" , expiry-date= \"{LATER}\""),
        format!("ongoing-request= false, expiry-date={LATER}"),
        format!("ongoing-request=false , expiry-date={LATER}"),
        format!("ongoing-request=false, expiry-day={LATER}"),
        format!("ongoing-requests=false, expiry-date={LATER}"),
        format!("ongoing-request, expiry-date={LATER}"),
        "ongoing-request=false, expiry-date".to_string(),
        "ongoing-request=false, expiry-date=Fri, 01 Jan 2100  00:00:00 GMT".to_string(),
    ] {
        assert!(gone(&value), "{value}");
    }
}

#[test]
fn the_weekday_of_an_expiry_is_not_held_against_its_date() {
    assert!(!gone(
        "ongoing-request=false, expiry-date=Mon, 01 Jan 2100 00:00:00 GMT"
    ));
    assert!(!gone(
        "ongoing-request=false, expiry-date=Fri, 31 Dec 9999 00:00:00 GMT"
    ));
    assert!(gone("ongoing-request=false, expiry-date=Day, 01 Jan 2100 00:00:00 GMT"));
}
