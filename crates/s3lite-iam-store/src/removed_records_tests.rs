use super::*;
use s3lite_types::reloc::iam::{GroupInfo, MappedPolicy, PolicyDoc, UserIdentity};
use s3lite_time::Timestamp;

#[test]
fn only_iam_records_have_a_kept_removal() {
    assert_eq!(removed_path("config/iam/users/a/identity.json").unwrap(), "config/iam-removed/users/a/identity.json");
    assert_eq!(removed_path("config/config.json"), None);
    assert_eq!(record_path("config/iam-removed/groups/g/members.json"), "config/iam/groups/g/members.json");
    assert!(!removals_are_real(&SysDirs::standard()));
    assert!(removals_are_real(&SysDirs::for_vendor(&Vendor::new("acme").unwrap())));
}

#[test]
fn a_tombstone_of_any_record_is_a_removal() {
    assert!(is_removal(&UserIdentity { deleted: true, ..Default::default() }));
    assert!(is_removal(&GroupInfo { deleted: true, ..Default::default() }));
    assert!(is_removal(&MappedPolicy { deleted: true, ..Default::default() }));
    assert!(is_removal(&PolicyDoc { deleted: true, ..Default::default() }));
    assert!(!is_removal(&UserIdentity::default()));
    assert!(!is_removal(&String::new()));
}

#[test]
fn a_removal_stands_until_the_record_is_newer() {
    let at = |seconds| Timestamp::from_secs_nanos(seconds, 0);
    let record = |seconds| serde_json::to_vec(&UserIdentity { updated_at: at(seconds), ..Default::default() }).unwrap();
    assert!(removal_stands(&record(10), &at(30), &record(20)));
    assert!(removal_stands(&record(20), &at(30), &record(20)));
    assert!(!removal_stands(&record(21), &at(30), &record(20)));
    assert!(!removal_stands(b"{}", &at(30), &record(20)));
    assert!(removal_stands(b"{}", &at(10), &record(20)));
}

#[test]
fn a_record_that_cannot_be_read_is_not_stored_in_the_shared_form() {
    let path = "config/iam/users/a/identity.json";
    assert!(shared_record_form(path, &UserIdentity::default(), b"not a record".to_vec()).is_err());
}

#[test]
fn a_record_without_credentials_loses_only_what_was_never_set() {
    let path = "config/iam/users/a/identity.json";
    let stored = br#"{"version":1,"revokedBefore":"0001-01-01T00:00:00Z","expiresAt":"0001-01-01T00:00:00Z"}"#.to_vec();

    let shared = shared_record_form(path, &UserIdentity::default(), stored).unwrap();

    assert_eq!(shared, br#"{"version":1}"#);
}
