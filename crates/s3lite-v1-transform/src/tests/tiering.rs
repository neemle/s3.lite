use super::spelled;
use super::support::{entries, transform};
use s3lite_ports::ports::transform::TierFormat;
use s3lite_stored_model::{RestoreState, TransformError, Transition};
use xxhash_rust::xxh3::xxh3_64;

const STATUS: (&str, &str) = ("x-s3lite-internal-transition-status", "complete");
const OBJECT: (&str, &str) = ("x-s3lite-internal-transitioned-object", "a/b/c/d");
const REMOTE: (&str, &str) = ("x-s3lite-internal-transitioned-versionID", "v7");
const TIER: (&str, &str) = ("x-s3lite-internal-transition-tier", "COLD");
const NEW_YEAR: i64 = 4_102_444_800;

fn moved(remote_version: &str) -> Transition {
    Transition {
        object: "a/b/c/d".to_string(),
        remote_version: remote_version.to_string(),
        tier: "COLD".to_string(),
    }
}

fn read(system: &[(&str, &str)]) -> Result<Option<Transition>, TransformError> {
    transform().read_transition(&entries(system))
}

#[test]
fn a_version_is_on_a_tier_only_when_the_move_is_complete() {
    assert_eq!(read(&[]), Ok(None));
    let pending = ("x-s3lite-internal-transition-status", "pending");
    assert_eq!(read(&[pending, OBJECT, TIER]), Ok(None));
    let cased = ("x-s3lite-internal-transition-status", "Complete");
    assert_eq!(read(&[cased, OBJECT, TIER]), Ok(None));
    assert_eq!(read(&[STATUS, OBJECT, REMOTE, TIER]), Ok(Some(moved("v7"))));
    assert_eq!(read(&[STATUS, OBJECT, TIER]), Ok(Some(moved(""))));
}

#[test]
fn a_move_is_read_under_either_name_and_not_in_the_capitalised_form() {
    let other = [
        (spelled("x-{v}-internal-transition-status"), "complete"),
        (spelled("x-{V}-Internal-transitioned-object"), "a/b/c/d"),
        (spelled("x-{v}-internal-transition-tier"), "COLD"),
    ];
    assert_eq!(read(&other), Ok(Some(moved(""))));
    let capitalised = ("X-S3lite-Internal-transition-status", "complete");
    assert_eq!(read(&[capitalised, OBJECT, TIER]), Ok(None));
}

#[test]
fn a_field_a_complete_move_does_not_record_is_empty() {
    let blank = Transition {
        object: String::new(),
        remote_version: String::new(),
        tier: String::new(),
    };
    assert_eq!(read(&[STATUS]), Ok(Some(blank)));
    let untiered = Transition {
        tier: String::new(),
        ..moved("")
    };
    assert_eq!(read(&[STATUS, OBJECT]), Ok(Some(untiered)));
}

#[test]
fn a_recorded_field_that_is_no_text_is_damaged() {
    let damaged = Err(TransformError::Damaged("transition"));
    for name in [OBJECT.0, TIER.0, REMOTE.0] {
        let mut system = entries(&[STATUS]);
        system.push((name.as_bytes().to_vec(), vec![0xFF]));
        assert_eq!(transform().read_transition(&system), damaged, "{name}");
    }
}

#[test]
fn a_free_version_remembers_the_remote_object_without_a_status() {
    let free = ("x-s3lite-internal-free-version", "");
    assert_eq!(read(&[free, OBJECT, REMOTE, TIER]), Ok(Some(moved("v7"))));
    assert_eq!(read(&[free, OBJECT, TIER]), Ok(Some(moved(""))));
    assert_eq!(read(&[OBJECT, REMOTE, TIER]), Ok(None));
    let capitalised = ("X-S3lite-Internal-free-version", "");
    assert_eq!(read(&[capitalised, OBJECT, TIER]), Ok(None));
}

#[test]
fn the_move_is_written_in_lower_case_with_the_version_key_always_present() {
    let written = transform().transition_entries(&moved(""));
    let empty = (REMOTE.0, "");
    assert_eq!(written, entries(&[STATUS, OBJECT, empty, TIER]));
}

#[test]
fn a_remote_object_is_named_by_deployment_bucket_and_a_fresh_identifier() {
    let id = [
        0x3f, 0xa2, 0x00, 0x01, 0x02, 0x03, 0x40, 0x05, 0x86, 0x07, 0x08, 0x09, 0x0a, 0x0b, 0x0c, 0x0d,
    ];
    let name = transform().remote_object_name("deploy-1", "photos", id);
    let hash = xxh3_64(b"deploy-1/photos");
    let wanted = format!("{hash:x}/3f/a2/3fa20001-0203-4005-8607-08090a0b0c0d");
    assert_eq!(name, wanted);
}

#[test]
fn a_tier_prefix_is_joined_with_one_slash() {
    let key = |prefix| transform().remote_key(prefix, "h/aa/bb/u");
    assert_eq!(key(""), "h/aa/bb/u");
    assert_eq!(key("cold"), "cold/h/aa/bb/u");
    assert_eq!(key("cold/"), "cold/h/aa/bb/u");
    assert_eq!(key("cold///"), "cold/h/aa/bb/u");
    assert_eq!(key("///"), "h/aa/bb/u");
    assert_eq!(key("/a//b"), "/a//b/h/aa/bb/u");
}

#[test]
fn a_restore_entry_states_a_running_or_finished_restore() {
    let read = |value| transform().read_restore(value);
    assert_eq!(read(r#"ongoing-request="true""#), Some(RestoreState::Ongoing));
    assert_eq!(read(" ongoing-request =true"), Some(RestoreState::Ongoing));
    let done = Some(RestoreState::Restored { expires_unix: NEW_YEAR });
    assert_eq!(
        read(r#"ongoing-request="false", expiry-date="Fri, 01 Jan 2100 00:00:00 GMT""#),
        done
    );
    assert_eq!(
        read("ongoing-request=false,  expiry-date =Fri, 1 Jan 2100 00:00:00 GMT"),
        done
    );
}

#[test]
fn the_day_name_and_the_quotes_of_a_date_are_not_checked_against_it() {
    let done = Some(RestoreState::Restored { expires_unix: NEW_YEAR });
    let values = [
        r#"ongoing-request="false", expiry-date="Thu, 01 Jan 2100 00:00:00 GMT""#,
        r#"ongoing-request="false", expiry-date=Fri, 01 Jan 2100 00:00:00 GMT""#,
        r#"ongoing-request="false", expiry-date=""Fri, 01 Jan 2100 00:00:00 GMT"#,
        r#"ongoing-request="false", expiry-date="Fri,  1 Jan 2100 00:00:00 GMT""#,
    ];
    for value in values {
        assert_eq!(transform().read_restore(value), done, "{value}");
    }
}

#[test]
fn any_other_restore_value_states_nothing() {
    let cases = [
        "",
        "ongoing-request",
        r#"other="true""#,
        r#"ongoing-request="maybe""#,
        r#"ongoing-request="false""#,
        r#"ongoing-request="true", expiry-date="Fri, 01 Jan 2100 00:00:00 GMT""#,
        r#"ongoing-request="false", expiry-date"#,
        r#"ongoing-request="false", until="Fri, 01 Jan 2100 00:00:00 GMT""#,
        r#"ongoing-request="false", expiry-date= "Fri, 01 Jan 2100 00:00:00 GMT""#,
        r#"ongoing-request="false", expiry-date="Xyz, 01 Jan 2100 00:00:00 GMT""#,
        r#"ongoing-request="false", expiry-date="fri, 01 Jan 2100 00:00:00 GMT""#,
        r#"ongoing-request="false", expiry-date="Fri 01 Jan 2100 00:00:00 GMT""#,
        r#"ongoing-request="false", expiry-date="Friday, 01 Jan 2100 00:00:00 GMT""#,
        r#"ongoing-request="false", expiry-date="tomorrow""#,
        r#"ongoing-request="false", expiry-date="Fri,  01 Jan 2100 00:00:00 GMT""#,
        r#"ongoing-request="false", expiry-date="Fri,   1 Jan 2100 00:00:00 GMT""#,
        r#"ongoing-request="false", expiry-date="Fri, tomorrow""#,
    ];
    for value in cases {
        assert_eq!(transform().read_restore(value), None, "{value}");
    }
}

#[test]
fn a_restore_state_is_written_in_the_usual_form() {
    let ongoing = transform().restore_value(RestoreState::Ongoing);
    assert_eq!(ongoing, Ok(r#"ongoing-request="true""#.to_string()));
    let done = transform().restore_value(RestoreState::Restored { expires_unix: NEW_YEAR });
    let wanted = r#"ongoing-request="false", expiry-date="Fri, 01 Jan 2100 00:00:00 GMT""#;
    assert_eq!(done, Ok(wanted.to_string()));
    let never = transform().restore_value(RestoreState::Restored { expires_unix: i64::MAX });
    assert_eq!(never, Err(TransformError::Invalid("expiry date")));
}

#[test]
fn a_time_after_the_year_9999_has_no_restore_form() {
    let state = RestoreState::Restored {
        expires_unix: 253_402_300_800,
    };
    let written = transform().restore_value(state);
    assert_eq!(written, Err(TransformError::Invalid("expiry date")));
}
