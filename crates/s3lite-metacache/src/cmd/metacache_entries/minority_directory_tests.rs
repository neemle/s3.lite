use super::*;
use s3lite_time::Timestamp;
use s3lite_types::cmd::{FileInfo, XlMetaV2};

#[test]
fn a_minority_directory_cannot_replace_two_agreeing_object_replicas() {
    let name = "reports/annual/";
    let version_id = uuid::Uuid::from_u128(8).to_string();
    let tombstone = FileInfo {
        volume: "reports".into(), name: name.into(), version_id: version_id.clone(), deleted: true,
        mod_time: Timestamp::from_secs_nanos(1_700_000_000, 0), ..Default::default()
    };
    let mut metadata = XlMetaV2::default();
    metadata.add_version(tombstone).unwrap();
    let stored = MetaCacheEntry { name: name.into(), metadata: metadata.append_to(Vec::new()).unwrap(), ..Default::default() };
    let directory = MetaCacheEntry { name: name.into(), ..Default::default() };
    let mut replicas = MetaCacheEntries(vec![stored.clone(), stored.clone(), directory.clone()]);
    let mut quorum = MetadataResolutionParams { dir_quorum: 2, obj_quorum: 2, strict: true, ..Default::default() };
    let (result, agreed) = replicas.resolve(&mut quorum);
    assert!(agreed);
    let mut entry = result.unwrap();
    assert!(entry.is_object_dir());
    assert_eq!(entry.file_info("reports").unwrap().version_id, version_id);

    quorum.obj_quorum = 1;
    let mut split = MetaCacheEntries(vec![directory, stored]);
    let (entry, agreed) = split.resolve(&mut quorum);
    assert!(entry.is_none() && !agreed, "a split without agreeing replicas stays unresolved");
}
