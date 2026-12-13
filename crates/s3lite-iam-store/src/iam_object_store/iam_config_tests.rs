use super::*;
use serde_json::{Value, json};
use s3lite_time::Timestamp;
use std::any::Any;

#[test]
fn the_second_slash_of_a_path_is_found_only_when_there_is_one() {
    assert_eq!(find_second_index("a/b/c", "/"), 3);
    assert_eq!(find_second_index("a/b", "/"), -1, "one slash is not two");
    assert_eq!(find_second_index("abc", "/"), -1);
}

#[test]
fn a_path_is_split_after_its_first_or_its_second_slash() {
    assert_eq!(split_path("users/alice/identity.json", false), ("users/".to_string(), "alice/identity.json".to_string()));
    assert_eq!(split_path("users/alice/identity.json", true), ("users/alice/".to_string(), "identity.json".to_string()));
    assert_eq!(split_path("users/alice", true), ("users/alice".to_string(), String::new()));
    assert_eq!(split_path("alice", false), ("alice".to_string(), String::new()));
}

#[test]
fn a_name_with_an_ascii_component_that_is_too_long_cannot_be_stored_and_others_can() {
    let sys_dirs = SysDirs::standard();
    let name = |component: &str| format!("config/iam/users/{component}/identity.json");
    assert!(iam_config_name_unstorable(&name(&"a".repeat(300)), &sys_dirs));
    assert!(!iam_config_name_unstorable(&name("alice"), &sys_dirs));
    assert!(!iam_config_name_unstorable(&name(&"\u{e9}".repeat(200)), &sys_dirs), "a component of wide characters is stored by the drives that can");
    assert!(!iam_config_name_unstorable("", &sys_dirs), "a name that is no name is no stored name either");
}

#[test]
fn a_load_phase_is_logged_only_when_it_took_longer_than_the_threshold() {
    let asked = std::cell::Cell::new(0);
    let started = std::time::Instant::now();
    log_if_slow(Duration::from_secs(3600), started, |_| {
        asked.set(asked.get() + 1);
        String::new()
    });
    assert_eq!(asked.get(), 0);
    std::thread::sleep(Duration::from_millis(2));
    log_if_slow(Duration::ZERO, started, |seconds| {
        asked.set(asked.get() + 1);
        format!("took {seconds}")
    });
    assert_eq!(asked.get(), 1);
}

#[test]
fn account_and_group_records_use_their_own_storage_prefixes() {
    for (kind, users, mappings) in [
        (REG_USER, "config/iam/users/", "config/iam/policydb/users/"),
        (SVC_USER, "config/iam/service-accounts/", "config/iam/policydb/service-accounts/"),
        (STS_USER, "config/iam/sts/", "config/iam/policydb/sts-users/"),
    ] {
        assert_eq!(iam_users_prefix(kind), users);
        assert_eq!(policy_db_prefix(kind, false), mappings);
        assert_eq!(policy_db_prefix(kind, true), "config/iam/policydb/groups/");
    }
    assert_eq!(get_iam_format_file_path(), "config/iam/format.json");
    assert_eq!(new_iam_format_version1().version, 1);
}

#[test]
fn record_paths_preserve_utf8_and_strip_only_the_terminal_json_extension() {
    let (prefix, file) = split_path("users/Élodie/archive.json.json", true);
    assert_eq!(prefix, "users/Élodie/");
    assert_eq!(record_name(&file), "archive.json");
    assert_eq!(record_name("archive.json.bkp"), "archive.json.bkp");
    assert_eq!(record_name("archive.JSON"), "archive.JSON");

    let dirs = SysDirs::standard();
    let id_path = |len| format!("config/iam/users/{}/identity.json", "a".repeat(len));
    assert!(!iam_config_name_unstorable(&id_path(255), &dirs));
    assert!(iam_config_name_unstorable(&id_path(256), &dirs));
}

#[test]
fn reader_absence_maps_only_missing_documents_and_stale_identities() {
    let missing = absent_as(anyhow::Error::new(ConfigError::NotFound).context("read policy"), IamError::NoSuchPolicy);
    assert_eq!(missing.downcast_ref::<IamError>(), Some(&IamError::NoSuchPolicy));
    let stale = absent_when_stale(anyhow::Error::new(IamRevisionError::StaleUpdate).context("read identity"));
    assert_eq!(stale.downcast_ref::<IamError>(), Some(&IamError::NoSuchUser));

    let other = anyhow::Error::new(IamRevisionError::IdentityGone).context("unrelated revision failure");
    let unchanged = absent_when_stale(absent_as(other, IamError::NoSuchPolicy));
    assert_eq!(unchanged.to_string(), "unrelated revision failure");
    assert_eq!(unchanged.downcast_ref::<IamRevisionError>(), Some(&IamRevisionError::IdentityGone));
}

fn round_trip<T: Any + Send + Sync + Default>(item: &T) -> (T, Value) {
    let bytes = marshal_iam_any(item).unwrap();
    let mut decoded = T::default();
    unmarshal_iam_any(&bytes, &mut decoded).unwrap();
    (decoded, serde_json::from_slice(&bytes).unwrap())
}

#[test]
fn identity_mapping_and_revision_documents_round_trip_fixed_metadata() {
    let updated = Timestamp::from_secs_nanos(1_700_000_000, 0);
    let (identity, wire) = round_trip(&UserIdentity { version: 1, deleted: true, updated_at: updated, ..Default::default() });
    assert!(identity.deleted && identity.credentials.access_key.is_empty());
    assert_eq!(identity.updated_at, updated);
    assert_eq!(wire["updatedAt"], "2023-11-14T22:13:20Z");
    assert_eq!(wire["deleted"], true);

    let members = vec!["reader".to_string(), "writer".to_string()];
    let (group, wire) = round_trip(&GroupInfo { version: 1, members: members.clone(), updated_at: updated, ..Default::default() });
    assert_eq!(group.members, members);
    assert_eq!(wire["members"], json!(["reader", "writer"]));

    let (mapping, wire) = round_trip(&MappedPolicy { version: 1, policies: "read,write".to_string(), updated_at: updated, ..Default::default() });
    assert_eq!(mapping.to_slice(), ["read", "write"]);
    assert_eq!(wire["policy"], "read,write");

    let (revision, wire) = round_trip(&IamRevision { deleted: true, updated_at: updated, revoked_before: updated, ..Default::default() });
    assert!(revision.deleted);
    assert_eq!(revision.revoked_before, updated);
    assert!(wire.get("expiresAt").is_none());
}

fn sample_policy() -> crate::pkg::policy::Policy {
    serde_json::from_value(json!({
        "Version": "2012-10-17",
        "Statement": [{"Effect": "Allow", "Action": ["s3:GetObject"], "Resource": ["arn:aws:s3:::photos/*"]}]
    })).unwrap()
}

#[test]
fn policy_documents_and_other_supported_shapes_keep_their_values_on_disk() {
    let policy = sample_policy();
    let (doc, wire) = round_trip(&default_policy_doc(policy));
    assert_eq!(doc.version, 1);
    assert_eq!(wire["Policy"]["Statement"][0]["Effect"], "Allow");
    assert!(doc.policy.match_resource("photos/image.jpg"));
    assert!(!doc.policy.match_resource("archive/image.jpg"));

    let (format, wire) = round_trip(&new_iam_format_version1());
    assert_eq!(format.version, 1);
    assert_eq!(wire, json!({"version": 1}));
    let value = json!({"enabled": true, "groups": ["readers"]});
    assert_eq!(round_trip(&value).0, value);
    let text = "note <ready>".to_string();
    assert_eq!(round_trip(&text).0, text);
    let bytes = vec![1_u8, 0, 255];
    assert_eq!(round_trip(&bytes).0, bytes);
    let texts = HashMap::from([("policy".to_string(), "read".to_string())]);
    assert_eq!(round_trip(&texts).0, texts);
    let marked = HashMap::from([("configuration".to_string(), json!([1, false]))]);
    assert_eq!(round_trip(&marked).0, marked);
}

#[test]
fn codec_errors_leave_the_target_record_intact() {
    let mut unsupported = 9_u16;
    assert_eq!(marshal_iam_any(&unsupported).unwrap_err().to_string(), "unsupported IAM record type");
    assert_eq!(unmarshal_iam_any(b"7", &mut unsupported).unwrap_err().to_string(), "unsupported IAM record type");
    assert_eq!(unsupported, 9);

    let mut mapping = MappedPolicy { version: 1, policies: "read".to_string(), ..Default::default() };
    let error = unmarshal_iam_any(br#"{"version": 2, "policy": ["wrong type"]}"#, &mut mapping).unwrap_err();
    assert!(error.downcast_ref::<serde_json::Error>().unwrap().is_data());
    assert_eq!((mapping.version, mapping.policies.as_str()), (1, "read"));
}

#[test]
fn deleting_a_canned_policy_override_restores_the_native_document_only() {
    let mut docs = HashMap::new();
    set_default_canned_policies(&mut docs);
    let builtin = docs["readonly"].clone();
    let stamp = Timestamp::from_secs_nanos(1_700_000_000, 37);
    docs.insert("readonly".to_string(), PolicyDoc { version: 7, update_date: stamp, policy: sample_policy(), ..Default::default() });
    docs.insert("custom-photo".to_string(), default_policy_doc(sample_policy()));

    set_default_canned_policies(&mut docs);
    assert_eq!((docs["readonly"].version, docs["readonly"].update_date), (7, stamp));
    assert!(remove_policy_from_cache("readonly", &mut docs));
    assert_eq!(marshal_iam_any(&docs["readonly"]).unwrap(), marshal_iam_any(&builtin).unwrap());
    assert!(!remove_policy_from_cache("custom-photo", &mut docs));
    assert!(!docs.contains_key("custom-photo"));
    assert!(!remove_policy_from_cache("absent-policy", &mut docs));
}

#[test]
fn a_record_whose_shared_form_cannot_be_written_fails_the_save() {
    let cannot_be_written: crate::iam_store::SharedForm = |_, _, _| serde_json::from_str("no shared form");
    let record = MappedPolicy::default();
    let error = crate::iam_store::record_bytes("mapping.json", &record, Some(cannot_be_written)).unwrap_err();
    assert!(error.downcast_ref::<serde_json::Error>().is_some(), "{error:#}");

    let error = crate::iam_store::record_bytes("mapping.json", &9_u16, None).unwrap_err();
    assert_eq!(error.to_string(), "unsupported IAM record type");
}
