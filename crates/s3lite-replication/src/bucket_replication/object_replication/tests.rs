use super::*;

#[test]
fn the_status_the_source_records_names_the_reset_of_each_target_that_was_resynced() {
    let resynced = ReplicatedTargetInfo { arn: "arn:target:one".to_string(), resync_timestamp: "2024-01-02T03:04:05Z;reset-1".to_string(), ..Default::default() };
    let plain = ReplicatedTargetInfo { arn: "arn:target:two".to_string(), ..Default::default() };
    let infos = ReplicatedInfos { targets: vec![resynced.clone(), plain.clone()], ..Default::default() };
    let mut object = ObjectInfo::default();
    ObjectReplication::write_status(&mut object, "COMPLETED", &infos);
    assert_eq!(object.user_defined.get(&target_reset_header(&resynced.arn)), Some(&resynced.resync_timestamp));
    assert!(!object.user_defined.contains_key(&target_reset_header(&plain.arn)), "a target that was not resynced has no reset to record");
    assert!(object.user_defined.contains_key(xhttp::AMZ_BUCKET_REPLICATION_STATUS));
}
