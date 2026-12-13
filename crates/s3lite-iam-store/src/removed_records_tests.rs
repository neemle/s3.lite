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
