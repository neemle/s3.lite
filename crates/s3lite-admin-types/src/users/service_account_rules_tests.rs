use crate::{AddServiceAccountReq, UpdateServiceAccountReq};
use s3lite_time::Timestamp;

#[test]
fn service_account_descriptions_are_limited_in_bytes() {
    let fits = "é".repeat(128);
    let too_long = "é".repeat(129);
    let add = |description: &str| AddServiceAccountReq { description: description.into(), ..Default::default() };
    let update = |description: &str| UpdateServiceAccountReq { new_description: description.into(), ..Default::default() };

    add(&fits).ensure_valid().unwrap();
    update(&fits).ensure_valid().unwrap();
    assert!(add(&too_long).ensure_valid().is_err());
    assert!(update(&too_long).ensure_valid().is_err());
}

#[test]
fn service_account_names_start_with_an_ascii_letter_and_fit_in_32_bytes() {
    let longest = format!("a{}", "é".repeat(15));
    for (name, accepted) in [
        ("", true),
        ("backup-1_a", true),
        ("a b", true),
        (longest.as_str(), true),
        ("1abc", false),
        ("-abc", false),
        ("_abc", false),
        ("é", false),
        (&"a".repeat(33), false),
        (&format!("a{}", "é".repeat(16)), false),
    ] {
        let add = AddServiceAccountReq { name: name.into(), ..Default::default() };
        let update = UpdateServiceAccountReq { new_name: name.into(), ..Default::default() };
        assert_eq!(add.ensure_valid().is_ok(), accepted, "add {name}");
        assert_eq!(update.ensure_valid().is_ok(), accepted, "update {name}");
    }
}

#[test]
fn service_account_expirations_must_not_lie_in_the_past() {
    let past = Timestamp::from_unix(1_000_000_000, 0).unwrap();
    let later = Timestamp::from_unix(4_000_000_000, 0).unwrap();
    for (expiration, accepted) in [
        (None, true),
        (Some(Timestamp::zero()), true),
        (Some(Timestamp::epoch()), true),
        (Some(later), true),
        (Some(past), false),
    ] {
        let add = AddServiceAccountReq { expiration, ..Default::default() };
        let update = UpdateServiceAccountReq { new_expiration: expiration, ..Default::default() };
        assert_eq!(add.ensure_valid().is_ok(), accepted, "add {expiration:?}");
        assert_eq!(update.ensure_valid().is_ok(), accepted, "update {expiration:?}");
    }
}
