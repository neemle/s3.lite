//! Heal, user and service-account DTOs: validation rules, counters and merges.
use anyhow::anyhow;
use s3lite_admin_types::{
    AddServiceAccountReq, IAMErrEntity, IAMErrPolicyEntity, PolicyAssociationReq,
    UpdateServiceAccountReq,
};
use s3lite_admin_types::heal::{
    BgHealState, DRIVE_STATE_CORRUPT, DRIVE_STATE_MISSING, DRIVE_STATE_OFFLINE, DRIVE_STATE_OK,
    HEAL_DEEP_SCAN, HEAL_ITEM_BUCKET, HEAL_ITEM_BUCKET_METADATA, HEAL_ITEM_METADATA,
    HEAL_ITEM_OBJECT, HEAL_NORMAL_SCAN, HEAL_UNKNOWN_SCAN, HealDriveInfo, HealItemType, HealOpts,
    HealResultDrives, HealResultItem, HealScanMode, MRFStatus, SetStatus,
};
use s3lite_admin_types::info::Disk;
use base64::Engine as _;

#[test]
fn heal_scan_modes_and_options() {
    assert_eq!(HealScanMode::from(1), HEAL_NORMAL_SCAN);
    assert_eq!(HealScanMode::from(2).to_string(), "2");
    let heal_opts = HealOpts { recursive: true, scan_mode: HEAL_NORMAL_SCAN, ..Default::default() };
    assert!(heal_opts.equal(&heal_opts.clone()));
    for other in [
        HealOpts { recursive: false, ..heal_opts.clone() },
        HealOpts { dry_run: true, ..heal_opts.clone() },
        HealOpts { remove: true, ..heal_opts.clone() },
        HealOpts { scan_mode: HEAL_DEEP_SCAN, ..heal_opts },
    ] {
        assert!(!heal_opts.equal(&other), "{other:?}");
    }
    heal_opts.ensure_valid().unwrap();
    HealOpts { scan_mode: HEAL_DEEP_SCAN, ..Default::default() }.ensure_valid().unwrap();
    assert_eq!(HealOpts { scan_mode: HEAL_UNKNOWN_SCAN, ..heal_opts }.ensure_valid().unwrap_err().to_string(), "invalid scan mode");
}

#[test]
fn heal_item_types_convert_from_text() {
    assert_eq!(HealItemType::from("object"), HEAL_ITEM_OBJECT);
    assert_eq!(HealItemType::from(String::from("bucket")), HEAL_ITEM_BUCKET);
    assert_eq!(HEAL_ITEM_METADATA.string(), "metadata");
    assert_eq!(HEAL_ITEM_BUCKET_METADATA.to_string(), "bucket-metadata");
}

fn drives(states: &[&str]) -> HealResultDrives {
    HealResultDrives { drives: states.iter().map(|heal_result_drive| HealDriveInfo { state: heal_result_drive.to_string(), ..Default::default() }).collect() }
}

#[test]
fn heal_result_counts_drives_by_state() {
    let heal_result_item = HealResultItem {
        before: drives(&[DRIVE_STATE_MISSING, DRIVE_STATE_OK, DRIVE_STATE_OK, DRIVE_STATE_CORRUPT, DRIVE_STATE_OFFLINE]),
        after: drives(&[DRIVE_STATE_OK, DRIVE_STATE_OK, DRIVE_STATE_OK, DRIVE_STATE_OFFLINE, DRIVE_STATE_OFFLINE]),
        ..Default::default()
    };
    assert_eq!(heal_result_item.get_missing_counts(), (1, 0));
    assert_eq!(heal_result_item.get_corrupted_counts(), (1, 0));
}

fn disk(endpoint: &str) -> Disk {
    Disk { endpoint: endpoint.into(), ..Default::default() }
}

fn base_bg_heal_state() -> BgHealState {
    let mut bg_heal_state = BgHealState {
        scanned_items_count: 1,
        heal_disks: vec!["d1".into()],
        offline_endpoints: vec!["o1".into()],
        sets: vec![SetStatus { id: "2".into(), total_objects: 5, disks: vec![disk("e1")], ..Default::default() }],
        ..Default::default()
    };
    bg_heal_state.mrf.insert("m".into(), MRFStatus { bytes_healed: 1, items_healed: 1 });
    bg_heal_state.sc_parity.insert("STANDARD".into(), 4);
    bg_heal_state
}

fn other_bg_heal_state() -> BgHealState {
    let mut other_bg_heal_state = BgHealState {
        scanned_items_count: 2,
        heal_disks: vec!["d1".into(), "d2".into()],
        offline_endpoints: vec!["o1".into(), "o2".into()],
        sets: vec![
            SetStatus { id: "2".into(), total_objects: 7, heal_status: "healing".into(), heal_priority: "high".into(), disks: vec![disk("e1"), disk("e2")], ..Default::default() },
            SetStatus { id: "1".into(), ..Default::default() },
        ],
        ..Default::default()
    };
    other_bg_heal_state.mrf.insert("m".into(), MRFStatus { bytes_healed: 10, items_healed: 2 });
    other_bg_heal_state.mrf.insert("n".into(), MRFStatus { bytes_healed: 3, items_healed: 3 });
    other_bg_heal_state.sc_parity.insert("STANDARD".into(), 9);
    other_bg_heal_state.sc_parity.insert("RRS".into(), 2);
    other_bg_heal_state
}

fn assert_merged_bg_heal_state(bg_heal_state: &BgHealState) {
    assert_eq!(bg_heal_state.scanned_items_count, 3);
    assert_eq!(bg_heal_state.heal_disks, vec!["d1", "d2"]);
    assert_eq!(bg_heal_state.offline_endpoints, vec!["o1", "o2"]);
    assert_eq!((bg_heal_state.mrf["m"].bytes_healed, bg_heal_state.mrf["m"].items_healed, bg_heal_state.mrf["n"].items_healed), (11, 3, 3));
    assert_eq!((bg_heal_state.sc_parity["STANDARD"], bg_heal_state.sc_parity["RRS"]), (4, 2));
    assert_eq!(bg_heal_state.sets.iter().map(|item| item.id.as_str()).collect::<Vec<_>>(), vec!["1", "2"]);
    let merged = &bg_heal_state.sets[1];
    assert_eq!((merged.total_objects, merged.heal_status.as_str(), merged.heal_priority.as_str()), (12, "healing", "high"));
    assert_eq!(merged.disks.len(), 2);
}

fn assert_existing_status_is_kept() {
    let mut keep = BgHealState { sets: vec![SetStatus { id: "1".into(), heal_status: "idle".into(), ..Default::default() }], ..Default::default() };
    keep.merge(&[BgHealState { sets: vec![SetStatus { id: "1".into(), heal_status: "healing".into(), ..Default::default() }], ..Default::default() }]);
    assert_eq!(keep.sets[0].heal_status, "idle");
}

#[test]
fn background_heal_states_merge() {
    let mut bg_heal_state = base_bg_heal_state();
    bg_heal_state.merge(&[other_bg_heal_state()]);
    assert_merged_bg_heal_state(&bg_heal_state);
    // a set that already has a status keeps it
    assert_existing_status_is_kept();
}

#[test]
fn service_account_requests_are_validated() {
    let ok = AddServiceAccountReq { name: "svc".into(), description: "d".into(), ..Default::default() };
    ok.ensure_valid().unwrap();
    let long_name = AddServiceAccountReq { name: "n".repeat(33), ..Default::default() };
    assert!(long_name.ensure_valid().unwrap_err().to_string().contains("name must be at most 32"));
    let long_desc = AddServiceAccountReq { description: "d".repeat(257), ..Default::default() };
    assert!(long_desc.ensure_valid().unwrap_err().to_string().contains("description must be at most 256"));
    let long_comment = AddServiceAccountReq { comment: "c".repeat(257), ..Default::default() };
    assert!(long_comment.ensure_valid().is_err());
    AddServiceAccountReq { name: "n".repeat(32), description: "d".repeat(256), ..Default::default() }.ensure_valid().unwrap();
}

#[test]
fn service_account_updates_are_validated() {
    UpdateServiceAccountReq::default().ensure_valid().unwrap();
    for status in ["on", "off", "enabled", "disabled"] {
        UpdateServiceAccountReq { new_status: status.into(), ..Default::default() }.ensure_valid().unwrap();
    }
    assert!(UpdateServiceAccountReq { new_status: "maybe".into(), ..Default::default() }.ensure_valid().unwrap_err().to_string().contains("on or off"));
    assert!(UpdateServiceAccountReq { new_name: "n".repeat(33), ..Default::default() }.ensure_valid().is_err());
    assert!(UpdateServiceAccountReq { new_description: "d".repeat(257), ..Default::default() }.ensure_valid().is_err());
}

#[test]
fn policy_associations_are_validated() {
    let ok = PolicyAssociationReq { policies: vec!["p".into()], user: "u".into(), ..Default::default() };
    ok.is_valid().unwrap();
    PolicyAssociationReq { policies: vec!["p".into()], group: "g".into(), ..Default::default() }.is_valid().unwrap();
    let message = |policy_association_req: PolicyAssociationReq| policy_association_req.is_valid().unwrap_err().to_string();
    assert!(message(PolicyAssociationReq::default()).contains("no policy names"));
    assert!(message(PolicyAssociationReq { policies: vec![String::new()], user: "u".into(), ..Default::default() }).contains("empty policy name"));
    assert!(message(PolicyAssociationReq { policies: vec!["p".into()], ..Default::default() }).contains("no user or group"));
    assert!(message(PolicyAssociationReq { policies: vec!["p".into()], user: "u".into(), group: "g".into(), ..Default::default() }).contains("not both"));
}

#[test]
fn iam_error_entities_keep_their_text_on_the_wire() {
    let iam_err_entity = IAMErrEntity { name: "alice".into(), error: anyhow::anyhow!("no such user").into() };
    let value = iam_err_entity.clone();
    assert!(value == iam_err_entity);
    assert!(IAMErrEntity::default() == IAMErrEntity::default());
    assert!(iam_err_entity != IAMErrEntity::default());
    let text = serde_json::to_string(&iam_err_entity).unwrap();
    let wire: serde_json::Value = serde_json::from_str(&text).unwrap();
    let mut values: Vec<&str> = wire.as_object().unwrap().values().map(|object| object.as_str().unwrap()).collect();
    values.sort();
    assert_eq!(values, vec!["alice", "no such user"]);
    let back: IAMErrEntity = serde_json::from_str(&text).unwrap();
    assert!(back == iam_err_entity);
    assert_eq!(back.error.to_string(), "no such user");

    let iam_err_policy_entity = IAMErrPolicyEntity { name: "p".into(), policies: vec!["a".into(), "b".into()], error: anyhow::anyhow!("denied").into() };
    let pc = iam_err_policy_entity.clone();
    assert!(pc == iam_err_policy_entity && iam_err_policy_entity != IAMErrPolicyEntity::default() && IAMErrPolicyEntity::default() == IAMErrPolicyEntity::default());
    let back: IAMErrPolicyEntity = serde_json::from_str(&serde_json::to_string(&iam_err_policy_entity).unwrap()).unwrap();
    assert!(back == iam_err_policy_entity);
    assert_eq!(back.error.to_string(), "denied");
}

#[test]
fn raw_json_members_follow_go_json_raw_message() {
    #[derive(serde::Serialize, serde::Deserialize, Default, Debug, PartialEq)]
    struct Holder {
        #[serde(with = "s3lite_admin_types::admin_rawjson")]
        raw: Vec<u8>,
    }
    let holder = Holder { raw: br#"{"a": 1}"#.to_vec() };
    assert_eq!(serde_json::to_string(&holder).unwrap(), r#"{"raw":{"a":1}}"#);
    assert_eq!(serde_json::from_str::<Holder>(r#"{"raw":[1, 2]}"#).unwrap().raw, b"[1,2]");
    assert_eq!(serde_json::to_string(&Holder::default()).unwrap(), r#"{"raw":null}"#);
    assert!(serde_json::from_str::<Holder>(r#"{"raw":null}"#).unwrap().raw.is_empty());
    // not valid JSON: written as null instead of corrupting the document
    assert_eq!(serde_json::to_string(&Holder { raw: b"{oops".to_vec() }).unwrap(), r#"{"raw":null}"#);
}
