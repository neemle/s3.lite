//! Heal, user and service-account DTOs: validation rules, counters and merges.
use s3lite_admin_types::*;

#[test]
fn heal_scan_modes_and_options() {
    assert_eq!(HealScanMode::from(1), HealNormalScan);
    assert_eq!(HealScanMode::from(2).to_string(), "2");
    let a = HealOpts { Recursive: true, ScanMode: HealNormalScan, ..Default::default() };
    assert!(a.Equal(&a.clone()));
    for other in [
        HealOpts { Recursive: false, ..a.clone() },
        HealOpts { DryRun: true, ..a.clone() },
        HealOpts { Remove: true, ..a.clone() },
        HealOpts { ScanMode: HealDeepScan, ..a },
    ] {
        assert!(!a.Equal(&other), "{other:?}");
    }
    a.Validate().unwrap();
    HealOpts { ScanMode: HealDeepScan, ..Default::default() }.Validate().unwrap();
    assert_eq!(HealOpts { ScanMode: HealUnknownScan, ..a }.Validate().unwrap_err().to_string(), "invalid scan mode");
}

#[test]
fn heal_item_types_convert_from_text() {
    assert_eq!(HealItemType::from("object"), HealItemObject);
    assert_eq!(HealItemType::from(String::from("bucket")), HealItemBucket);
    assert_eq!(HealItemMetadata.String(), "metadata");
    assert_eq!(HealItemBucketMetadata.to_string(), "bucket-metadata");
}

fn drives(states: &[&str]) -> HealResultDrives {
    HealResultDrives { Drives: states.iter().map(|s| HealDriveInfo { State: s.to_string(), ..Default::default() }).collect() }
}

#[test]
fn heal_result_counts_drives_by_state() {
    let r = HealResultItem {
        Before: drives(&[DriveStateMissing, DriveStateOk, DriveStateOk, DriveStateCorrupt, DriveStateOffline]),
        After: drives(&[DriveStateOk, DriveStateOk, DriveStateOk, DriveStateOffline, DriveStateOffline]),
        ..Default::default()
    };
    assert_eq!(r.GetMissingCounts(), (1, 0));
    assert_eq!(r.GetOfflineCounts(), (1, 2));
    assert_eq!(r.GetCorruptedCounts(), (1, 0));
    assert_eq!(r.GetOnlineCounts(), (2, 3));
}

fn disk(endpoint: &str) -> Disk {
    Disk { Endpoint: endpoint.into(), ..Default::default() }
}

#[test]
fn background_heal_states_merge() {
    let mut a = BgHealState {
        ScannedItemsCount: 1,
        HealDisks: vec!["d1".into()],
        OfflineEndpoints: vec!["o1".into()],
        Sets: vec![SetStatus { ID: "2".into(), TotalObjects: 5, Disks: vec![disk("e1")], ..Default::default() }],
        ..Default::default()
    };
    a.MRF.insert("m".into(), MRFStatus { BytesHealed: 1, ItemsHealed: 1 });
    a.SCParity.insert("STANDARD".into(), 4);
    let mut b = BgHealState {
        ScannedItemsCount: 2,
        HealDisks: vec!["d1".into(), "d2".into()],
        OfflineEndpoints: vec!["o1".into(), "o2".into()],
        Sets: vec![
            SetStatus { ID: "2".into(), TotalObjects: 7, HealStatus: "healing".into(), HealPriority: "high".into(), Disks: vec![disk("e1"), disk("e2")], ..Default::default() },
            SetStatus { ID: "1".into(), ..Default::default() },
        ],
        ..Default::default()
    };
    b.MRF.insert("m".into(), MRFStatus { BytesHealed: 10, ItemsHealed: 2 });
    b.MRF.insert("n".into(), MRFStatus { BytesHealed: 3, ItemsHealed: 3 });
    b.SCParity.insert("STANDARD".into(), 9);
    b.SCParity.insert("RRS".into(), 2);
    a.Merge(&[b]);
    assert_eq!(a.ScannedItemsCount, 3);
    assert_eq!(a.HealDisks, vec!["d1", "d2"]);
    assert_eq!(a.OfflineEndpoints, vec!["o1", "o2"]);
    assert_eq!((a.MRF["m"].BytesHealed, a.MRF["m"].ItemsHealed, a.MRF["n"].ItemsHealed), (11, 3, 3));
    assert_eq!((a.SCParity["STANDARD"], a.SCParity["RRS"]), (4, 2));
    assert_eq!(a.Sets.iter().map(|s| s.ID.as_str()).collect::<Vec<_>>(), vec!["1", "2"]);
    let merged = &a.Sets[1];
    assert_eq!((merged.TotalObjects, merged.HealStatus.as_str(), merged.HealPriority.as_str()), (12, "healing", "high"));
    assert_eq!(merged.Disks.len(), 2);
    // a set that already has a status keeps it
    let mut keep = BgHealState { Sets: vec![SetStatus { ID: "1".into(), HealStatus: "idle".into(), ..Default::default() }], ..Default::default() };
    keep.Merge(&[BgHealState { Sets: vec![SetStatus { ID: "1".into(), HealStatus: "healing".into(), ..Default::default() }], ..Default::default() }]);
    assert_eq!(keep.Sets[0].HealStatus, "idle");
}

#[test]
fn service_account_requests_are_validated() {
    let ok = AddServiceAccountReq { Name: "svc".into(), Description: "d".into(), ..Default::default() };
    ok.Validate().unwrap();
    let long_name = AddServiceAccountReq { Name: "n".repeat(33), ..Default::default() };
    assert!(long_name.Validate().unwrap_err().to_string().contains("name must be at most 32"));
    let long_desc = AddServiceAccountReq { Description: "d".repeat(257), ..Default::default() };
    assert!(long_desc.Validate().unwrap_err().to_string().contains("description must be at most 256"));
    let long_comment = AddServiceAccountReq { Comment: "c".repeat(257), ..Default::default() };
    assert!(long_comment.Validate().is_err());
    AddServiceAccountReq { Name: "n".repeat(32), Description: "d".repeat(256), ..Default::default() }.Validate().unwrap();
}

#[test]
fn service_account_updates_are_validated() {
    UpdateServiceAccountReq::default().Validate().unwrap();
    for status in ["on", "off", "enabled", "disabled"] {
        UpdateServiceAccountReq { NewStatus: status.into(), ..Default::default() }.Validate().unwrap();
    }
    assert!(UpdateServiceAccountReq { NewStatus: "maybe".into(), ..Default::default() }.Validate().unwrap_err().to_string().contains("on or off"));
    assert!(UpdateServiceAccountReq { NewName: "n".repeat(33), ..Default::default() }.Validate().is_err());
    assert!(UpdateServiceAccountReq { NewDescription: "d".repeat(257), ..Default::default() }.Validate().is_err());
}

#[test]
fn policy_associations_are_validated() {
    let ok = PolicyAssociationReq { Policies: vec!["p".into()], User: "u".into(), ..Default::default() };
    ok.IsValid().unwrap();
    PolicyAssociationReq { Policies: vec!["p".into()], Group: "g".into(), ..Default::default() }.IsValid().unwrap();
    let msg = |r: PolicyAssociationReq| r.IsValid().unwrap_err().to_string();
    assert!(msg(PolicyAssociationReq::default()).contains("no policy names"));
    assert!(msg(PolicyAssociationReq { Policies: vec![String::new()], User: "u".into(), ..Default::default() }).contains("empty policy name"));
    assert!(msg(PolicyAssociationReq { Policies: vec!["p".into()], ..Default::default() }).contains("no user or group"));
    assert!(msg(PolicyAssociationReq { Policies: vec!["p".into()], User: "u".into(), Group: "g".into(), ..Default::default() }).contains("not both"));
}

#[test]
fn iam_error_entities_keep_their_text_on_the_wire() {
    let e = IAMErrEntity { Name: "alice".into(), Error: anyhow::anyhow!("no such user").into() };
    let c = e.clone();
    assert!(c == e);
    assert!(IAMErrEntity::default() == IAMErrEntity::default());
    assert!(e != IAMErrEntity::default());
    let text = serde_json::to_string(&e).unwrap();
    let wire: serde_json::Value = serde_json::from_str(&text).unwrap();
    let mut values: Vec<&str> = wire.as_object().unwrap().values().map(|v| v.as_str().unwrap()).collect();
    values.sort();
    assert_eq!(values, vec!["alice", "no such user"]);
    let back: IAMErrEntity = serde_json::from_str(&text).unwrap();
    assert!(back == e);
    assert_eq!(back.Error.to_string(), "no such user");

    let p = IAMErrPolicyEntity { Name: "p".into(), Policies: vec!["a".into(), "b".into()], Error: anyhow::anyhow!("denied").into() };
    let pc = p.clone();
    assert!(pc == p && p != IAMErrPolicyEntity::default() && IAMErrPolicyEntity::default() == IAMErrPolicyEntity::default());
    let back: IAMErrPolicyEntity = serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
    assert!(back == p);
    assert_eq!(back.Error.to_string(), "denied");
}

#[test]
fn raw_json_members_follow_go_json_raw_message() {
    #[derive(serde::Serialize, serde::Deserialize, Default, Debug, PartialEq)]
    struct Holder {
        #[serde(with = "s3lite_admin_types::admin_rawjson")]
        raw: Vec<u8>,
    }
    let h = Holder { raw: br#"{"a": 1}"#.to_vec() };
    assert_eq!(serde_json::to_string(&h).unwrap(), r#"{"raw":{"a":1}}"#);
    assert_eq!(serde_json::from_str::<Holder>(r#"{"raw":[1, 2]}"#).unwrap().raw, b"[1,2]");
    assert_eq!(serde_json::to_string(&Holder::default()).unwrap(), r#"{"raw":null}"#);
    assert!(serde_json::from_str::<Holder>(r#"{"raw":null}"#).unwrap().raw.is_empty());
    // not valid JSON: written as null instead of corrupting the document
    assert_eq!(serde_json::to_string(&Holder { raw: b"{oops".to_vec() }).unwrap(), r#"{"raw":null}"#);
}
